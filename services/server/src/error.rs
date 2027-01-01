use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use forexpro_oms::OmsError;
use forexpro_protocol::ApiErrorBody;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("{message}")]
    Api {
        status: StatusCode,
        code: &'static str,
        message: String,
        request_id: String,
    },

    #[error("database error")]
    Database {
        request_id: String,
        #[source]
        source: sqlx::Error,
    },
}

impl AppError {
    pub fn unauthorized(code: &'static str, message: impl Into<String>, request_id: &str) -> Self {
        Self::Api {
            status: StatusCode::UNAUTHORIZED,
            code,
            message: message.into(),
            request_id: request_id.to_string(),
        }
    }

    pub fn forbidden(message: impl Into<String>, request_id: &str) -> Self {
        Self::Api {
            status: StatusCode::FORBIDDEN,
            code: "FORBIDDEN",
            message: message.into(),
            request_id: request_id.to_string(),
        }
    }

    pub fn bad_request(code: &'static str, message: impl Into<String>, request_id: &str) -> Self {
        Self::Api {
            status: StatusCode::BAD_REQUEST,
            code,
            message: message.into(),
            request_id: request_id.to_string(),
        }
    }

    pub fn not_found(code: &'static str, message: impl Into<String>, request_id: &str) -> Self {
        Self::Api {
            status: StatusCode::NOT_FOUND,
            code,
            message: message.into(),
            request_id: request_id.to_string(),
        }
    }

    pub fn internal(code: &'static str, message: impl Into<String>, request_id: &str) -> Self {
        Self::Api {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code,
            message: message.into(),
            request_id: request_id.to_string(),
        }
    }

    pub fn from_oms(err: OmsError, request_id: &str) -> Self {
        let status = match &err {
            OmsError::RiskRejected(_) => StatusCode::UNPROCESSABLE_ENTITY,
            OmsError::Domain(_) | OmsError::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            OmsError::NotFound(_) => StatusCode::NOT_FOUND,
            OmsError::Conflict(_) => StatusCode::CONFLICT,
            OmsError::Lp(_) => StatusCode::BAD_GATEWAY,
        };
        Self::Api {
            status,
            code: err.code(),
            message: err.to_string(),
            request_id: request_id.to_string(),
        }
    }

    pub fn database(source: sqlx::Error, request_id: &str) -> Self {
        Self::Database {
            request_id: request_id.to_string(),
            source,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            Self::Api {
                status,
                code,
                message,
                request_id,
            } => (status, Json(ApiErrorBody::new(code, message, request_id))).into_response(),
            Self::Database { request_id, source } => {
                // Log internal SQLx error without exposing schema or credentials to the client
                tracing::error!(%request_id, error = %source, "database operation failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiErrorBody::new(
                        "DATABASE_ERROR",
                        "Internal database operation failed",
                        request_id,
                    )),
                )
                    .into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn database_error_never_leaks_internal_details() -> Result<(), Box<dyn std::error::Error>>
    {
        let err = AppError::database(
            sqlx::Error::Configuration("password=secret_leak".into()),
            "req_99",
        );
        let resp = err.into_response();
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64).await?;
        let text = String::from_utf8(bytes.to_vec())?;
        assert!(!text.contains("secret_leak"));
        assert!(text.contains("DATABASE_ERROR"));
        assert!(text.contains("req_99"));
        Ok(())
    }
}
