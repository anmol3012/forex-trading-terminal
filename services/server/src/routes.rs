use crate::auth::{AccessClaims, AuthService};
use crate::error::AppError;
use crate::state::{
    build_account_summary_dto, build_position_dto, order_to_dto, quote_to_dto, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use forexpro_domain::{OrderType, Side, Symbol, TimeInForce, Timeframe, UserRole};
use forexpro_oms::{OmsError, SubmitOrderCommand};
use forexpro_protocol::{
    AccountSummaryDto, AdminOverviewDto, AdminPositionDto, ApiErrorBody, AuditLogDto,
    AuthConfigResponse, AuthTokensResponse, CandleDto, ClosePositionRequest, ExecutionDto,
    GoogleLoginRequest, InstrumentDto, KillSwitchRequest, LoginRequest, LoginResponse,
    LogoutRequest, LpStatusDto, ModifyOrderRequest, ModifyPositionRequest, OrderDto,
    OrderPreviewRequest, OrderPreviewResponse, PlaceOrderAcceptedResponse, PlaceOrderRequest,
    PositionDto, QuoteDto, RefreshTokenRequest, RegisterPushTokenRequest, RegisterRequest,
    SessionDto, StatementResponse, SymbolExposureDto, UpdateInstrumentAdminRequest,
    UpdateRiskLimitsRequest, UserProfileDto, Verify2faRequest,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub type ApiResult<T> = Result<T, AppError>;

fn err_resp(
    status: StatusCode,
    code: &'static str,
    message: impl Into<String>,
    request_id: &str,
) -> AppError {
    AppError::Api {
        status,
        code,
        message: message.into(),
        request_id: request_id.to_string(),
    }
}

fn req_id(headers: &HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| format!("req_{}", Uuid::new_v4().simple()))
}

async fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
    request_id: &str,
) -> Result<AccessClaims, AppError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or_else(|| {
            AppError::unauthorized(
                "UNAUTHORIZED",
                "Missing Bearer authorization token",
                request_id,
            )
        })?;

    state
        .auth
        .verify_access_token(token)
        .await
        .map_err(|msg| AppError::unauthorized("INVALID_TOKEN", msg, request_id))
}

async fn require_admin(
    state: &AppState,
    headers: &HeaderMap,
    request_id: &str,
) -> Result<AccessClaims, AppError> {
    let claims = require_auth(state, headers, request_id).await?;
    if claims.role != "admin" && claims.role != "risk_officer" {
        return Err(AppError::forbidden(
            "Admin or risk officer role required",
            request_id,
        ));
    }
    Ok(claims)
}

fn parse_side(raw: &str, request_id: &str) -> Result<Side, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        _ => Err(AppError::bad_request(
            "INVALID_SIDE",
            "side must be 'buy' or 'sell'",
            request_id,
        )),
    }
}

fn parse_order_type(raw: &str, request_id: &str) -> Result<OrderType, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "market" => Ok(OrderType::Market),
        "limit" => Ok(OrderType::Limit),
        "stop" => Ok(OrderType::Stop),
        "stop_limit" => Ok(OrderType::StopLimit),
        _ => Err(AppError::bad_request(
            "INVALID_ORDER_TYPE",
            "type must be market, limit, stop, or stop_limit",
            request_id,
        )),
    }
}

fn parse_tif(raw: &str, request_id: &str) -> Result<TimeInForce, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gtc" => Ok(TimeInForce::Gtc),
        "ioc" => Ok(TimeInForce::Ioc),
        "fok" => Ok(TimeInForce::Fok),
        "day" => Ok(TimeInForce::Day),
        _ => Err(AppError::bad_request(
            "INVALID_TIF",
            "time_in_force must be gtc, ioc, fok, or day",
            request_id,
        )),
    }
}

fn map_oms_err(err: OmsError, request_id: &str) -> AppError {
    AppError::from_oms(err, request_id)
}

pub async fn healthz(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "environment": state.environment,
        "ts": Utc::now()
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/health",
    responses(
        (status = 200, description = "Service & database readiness", body = forexpro_protocol::HealthStatusDto),
        (status = 503, description = "Dependency not ready", body = forexpro_protocol::HealthStatusDto)
    ),
    tag = "System"
)]
pub async fn readyz(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let db_status = match &state.db {
        Some(db) => match db.health_check().await {
            Ok(()) => "ok".to_string(),
            Err(_) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(forexpro_protocol::HealthStatusDto {
                        status: "not_ready".to_string(),
                        database: "error".to_string(),
                        lp_connected: false,
                        environment: state.environment.clone(),
                        ts: Utc::now(),
                    }),
                );
            }
        },
        None => "memory".to_string(),
    };

    let lp_connected = state
        .oms
        .router()
        .snapshot_metrics()
        .await
        .iter()
        .any(|m| m.connected);

    (
        StatusCode::OK,
        Json(forexpro_protocol::HealthStatusDto {
            status: "ready".to_string(),
            database: db_status,
            lp_connected,
            environment: state.environment.clone(),
            ts: Utc::now(),
        }),
    )
}

pub async fn metrics_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match &state.prometheus {
        Some(handle) => (StatusCode::OK, handle.render()),
        None => (
            StatusCode::OK,
            "# prometheus exporter disabled\n".to_string(),
        ),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Login succeeded or 2FA required", body = LoginResponse),
        (status = 401, description = "Invalid credentials", body = ApiErrorBody)
    ),
    tag = "Auth"
)]
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> ApiResult<Json<LoginResponse>> {
    let rid = req_id(&headers);
    let user = state
        .auth
        .authenticate_password(&body.email, &body.password)
        .await
        .ok_or_else(|| {
            err_resp(
                StatusCode::UNAUTHORIZED,
                "INVALID_CREDENTIALS",
                "Invalid email or password",
                &rid,
            )
        })?;

    if user.totp_enabled {
        let challenge = state
            .auth
            .issue_2fa_challenge(user.id.as_str(), &body.device_name, &body.platform)
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "AUTH_ERROR", e, &rid))?;
        return Ok(Json(LoginResponse {
            requires_2fa: true,
            challenge_token: Some(challenge),
            access_token: None,
            refresh_token: None,
            expires_in: None,
            environment: state.environment.clone(),
        }));
    }

    let (access, refresh, _) = state
        .auth
        .create_session_and_tokens(&user, &body.device_name, &body.platform)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "AUTH_ERROR", e, &rid))?;

    state
        .record_audit(
            None,
            "LOGIN",
            "user",
            Some(user.id.as_str().to_string()),
            serde_json::json!({ "platform": body.platform }),
        )
        .await;

    Ok(Json(LoginResponse {
        requires_2fa: false,
        challenge_token: None,
        access_token: Some(access),
        refresh_token: Some(refresh),
        expires_in: Some(state.auth.config().access_ttl_secs),
        environment: state.environment.clone(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/config",
    responses((status = 200, description = "Public auth capabilities", body = AuthConfigResponse)),
    tag = "Auth"
)]
pub async fn auth_config(State(state): State<Arc<AppState>>) -> Json<AuthConfigResponse> {
    Json(AuthConfigResponse {
        registration_enabled: true,
        google_enabled: state.google_client_id.is_some(),
        google_client_id: state.google_client_id.clone(),
        environment: state.environment.clone(),
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Demo trader account registered", body = AuthTokensResponse),
        (status = 400, description = "Invalid email or password", body = ApiErrorBody),
        (status = 409, description = "Email already registered", body = ApiErrorBody)
    ),
    tag = "Auth"
)]
pub async fn register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterRequest>,
) -> ApiResult<(StatusCode, Json<AuthTokensResponse>)> {
    let rid = req_id(&headers);
    let (user, account_id) = state
        .auth
        .register_user(&body.email, &body.password)
        .await
        .map_err(|(code, msg)| {
            let status = match code {
                "EMAIL_ALREADY_EXISTS" => StatusCode::CONFLICT,
                "INVALID_EMAIL" | "INVALID_PASSWORD" => StatusCode::BAD_REQUEST,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            err_resp(status, code, msg, &rid)
        })?;

    state
        .provision_demo_account(user.id.as_str(), &account_id)
        .await;

    let (access, refresh, _) = state
        .auth
        .create_session_and_tokens(&user, &body.device_name, &body.platform)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "AUTH_ERROR", e, &rid))?;

    state
        .record_audit(
            None,
            "REGISTER",
            "user",
            Some(user.id.as_str().to_string()),
            serde_json::json!({ "platform": body.platform, "account_id": account_id }),
        )
        .await;

    Ok((
        StatusCode::CREATED,
        Json(AuthTokensResponse {
            access_token: access,
            refresh_token: refresh,
            expires_in: state.auth.config().access_ttl_secs,
            environment: state.environment.clone(),
        }),
    ))
}

#[derive(Debug, Deserialize)]
struct GoogleTokenInfo {
    aud: Option<String>,
    email: Option<String>,
    email_verified: Option<serde_json::Value>,
    exp: Option<serde_json::Value>,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/google",
    request_body = GoogleLoginRequest,
    responses(
        (status = 200, description = "Authenticated with Google ID token", body = AuthTokensResponse),
        (status = 401, description = "Invalid Google token", body = ApiErrorBody),
        (status = 503, description = "Google Sign-In not configured", body = ApiErrorBody)
    ),
    tag = "Auth"
)]
pub async fn google_login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<GoogleLoginRequest>,
) -> ApiResult<Json<AuthTokensResponse>> {
    let rid = req_id(&headers);
    let Some(expected_client_id) = state.google_client_id.as_deref() else {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "GOOGLE_AUTH_NOT_CONFIGURED",
            "Google Sign-In is not configured on this server (set GOOGLE_CLIENT_ID)",
            &rid,
        ));
    };

    let raw_token = body.id_token.trim();
    if raw_token.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "MISSING_GOOGLE_TOKEN",
            "Missing Google ID token",
            &rid,
        ));
    }

    let resp = state
        .http
        .get("https://oauth2.googleapis.com/tokeninfo")
        .query(&[("id_token", raw_token)])
        .send()
        .await
        .map_err(|e| {
            err_resp(
                StatusCode::BAD_GATEWAY,
                "GOOGLE_VERIFY_FAILED",
                format!("Failed to reach Google token verification endpoint: {e}"),
                &rid,
            )
        })?;

    if !resp.status().is_success() {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "INVALID_GOOGLE_TOKEN",
            "Invalid or expired Google ID token",
            &rid,
        ));
    }

    let info: GoogleTokenInfo = resp.json().await.map_err(|_| {
        err_resp(
            StatusCode::UNAUTHORIZED,
            "INVALID_GOOGLE_TOKEN",
            "Malformed Google token verification response",
            &rid,
        )
    })?;

    if info.aud.as_deref() != Some(expected_client_id) {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "INVALID_GOOGLE_AUDIENCE",
            "Google ID token audience does not match configured GOOGLE_CLIENT_ID",
            &rid,
        ));
    }

    let email_verified = match info.email_verified.as_ref() {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    };
    if !email_verified {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "UNVERIFIED_GOOGLE_EMAIL",
            "Google account email must be verified",
            &rid,
        ));
    }

    if let Some(exp_val) = info.exp.as_ref() {
        let exp_secs = match exp_val {
            serde_json::Value::Number(n) => n.as_i64(),
            serde_json::Value::String(s) => s.parse::<i64>().ok(),
            _ => None,
        };
        if exp_secs.is_some_and(|exp| exp <= Utc::now().timestamp()) {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "EXPIRED_GOOGLE_TOKEN",
                "Google ID token has expired",
                &rid,
            ));
        }
    }

    let Some(email) = info.email.as_deref() else {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "MISSING_GOOGLE_EMAIL",
            "Google token did not include an email address",
            &rid,
        ));
    };

    let (user, account_id, created) = state
        .auth
        .find_or_create_oauth_user(email)
        .await
        .map_err(|(code, msg)| err_resp(StatusCode::UNAUTHORIZED, code, msg, &rid))?;

    if created {
        state
            .provision_demo_account(user.id.as_str(), &account_id)
            .await;
    }

    let (access, refresh, _) = state
        .auth
        .create_session_and_tokens(&user, &body.device_name, &body.platform)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "AUTH_ERROR", e, &rid))?;

    state
        .record_audit(
            None,
            if created {
                "REGISTER_GOOGLE"
            } else {
                "LOGIN_GOOGLE"
            },
            "user",
            Some(user.id.as_str().to_string()),
            serde_json::json!({ "platform": body.platform, "account_id": account_id }),
        )
        .await;

    Ok(Json(AuthTokensResponse {
        access_token: access,
        refresh_token: refresh,
        expires_in: state.auth.config().access_ttl_secs,
        environment: state.environment.clone(),
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/2fa",
    request_body = Verify2faRequest,
    responses(
        (status = 200, description = "2FA verified", body = AuthTokensResponse),
        (status = 401, description = "Invalid 2FA code", body = ApiErrorBody)
    ),
    tag = "Auth"
)]
pub async fn verify_2fa(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Verify2faRequest>,
) -> ApiResult<Json<AuthTokensResponse>> {
    let rid = req_id(&headers);
    let claims = state
        .auth
        .decode_2fa_challenge(&body.challenge_token)
        .map_err(|_| {
            err_resp(
                StatusCode::UNAUTHORIZED,
                "INVALID_CHALLENGE",
                "Invalid or expired 2FA challenge token",
                &rid,
            )
        })?;

    let (user, _) = state.auth.get_user(&claims.sub).await.ok_or_else(|| {
        err_resp(
            StatusCode::UNAUTHORIZED,
            "USER_NOT_FOUND",
            "User not found",
            &rid,
        )
    })?;

    let valid = user
        .totp_secret
        .as_deref()
        .is_some_and(|secret| AuthService::verify_totp(secret, &body.code));
    if !valid {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "INVALID_2FA_CODE",
            "Invalid TOTP code",
            &rid,
        ));
    }

    let (access, refresh, _) = state
        .auth
        .create_session_and_tokens(&user, &claims.device_name, &claims.platform)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "AUTH_ERROR", e, &rid))?;

    Ok(Json(AuthTokensResponse {
        access_token: access,
        refresh_token: refresh,
        expires_in: state.auth.config().access_ttl_secs,
        environment: state.environment.clone(),
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/refresh",
    request_body = RefreshTokenRequest,
    responses(
        (status = 200, description = "Tokens rotated", body = AuthTokensResponse),
        (status = 401, description = "Invalid refresh token", body = ApiErrorBody)
    ),
    tag = "Auth"
)]
pub async fn refresh_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RefreshTokenRequest>,
) -> ApiResult<Json<AuthTokensResponse>> {
    let rid = req_id(&headers);
    let (access, refresh) = state
        .auth
        .rotate_refresh_token(&body.refresh_token)
        .await
        .map_err(|msg| err_resp(StatusCode::UNAUTHORIZED, "INVALID_REFRESH_TOKEN", msg, &rid))?;

    Ok(Json(AuthTokensResponse {
        access_token: access,
        refresh_token: refresh,
        expires_in: state.auth.config().access_ttl_secs,
        environment: state.environment.clone(),
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    request_body = LogoutRequest,
    responses((status = 204, description = "Logged out")),
    tag = "Auth"
)]
pub async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(_body): Json<LogoutRequest>,
) -> ApiResult<StatusCode> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    state
        .auth
        .revoke_session(&claims.sub, &claims.session_id)
        .await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/api/v1/me",
    responses((status = 200, description = "Current profile", body = UserProfileDto)),
    tag = "Sessions"
)]
pub async fn get_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<UserProfileDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let (user, account_id) = state.auth.get_user(&claims.sub).await.ok_or_else(|| {
        err_resp(
            StatusCode::NOT_FOUND,
            "USER_NOT_FOUND",
            "User not found",
            &rid,
        )
    })?;
    let role_str = match user.role {
        UserRole::Trader => "trader",
        UserRole::Admin => "admin",
        UserRole::RiskOfficer => "risk_officer",
    };
    Ok(Json(UserProfileDto {
        id: user.id.as_str().to_string(),
        email: user.email,
        role: role_str.to_string(),
        user_group: user.user_group,
        totp_enabled: user.totp_enabled,
        environment: state.environment.clone(),
        account_id,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/sessions",
    responses((status = 200, description = "Active sessions", body = [SessionDto])),
    tag = "Sessions"
)]
pub async fn list_sessions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<SessionDto>>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let sessions = state
        .auth
        .list_sessions(&claims.sub)
        .await
        .into_iter()
        .map(|s| SessionDto {
            current: s.id.as_str() == claims.session_id,
            id: s.id.as_str().to_string(),
            device_name: s.device_name,
            platform: s.platform,
            last_seen_at: s.last_seen_at,
            created_at: s.created_at,
        })
        .collect();
    Ok(Json(sessions))
}

#[utoipa::path(
    delete,
    path = "/api/v1/sessions/{id}",
    params(("id" = String, Path, description = "Session ID")),
    responses((status = 204, description = "Session revoked")),
    tag = "Sessions"
)]
pub async fn delete_session(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    if !state.auth.revoke_session(&claims.sub, &id).await {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            "SESSION_NOT_FOUND",
            "Session not found",
            &rid,
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/devices/push-token",
    request_body = RegisterPushTokenRequest,
    responses((status = 204, description = "Push token registered")),
    tag = "Sessions"
)]
pub async fn register_push_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterPushTokenRequest>,
) -> ApiResult<StatusCode> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let _ = state
        .auth
        .register_push_token(&claims.sub, &body.device_id, &body.push_token)
        .await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/api/v1/instruments",
    responses((status = 200, description = "Tradable instruments", body = [InstrumentDto])),
    tag = "MarketData"
)]
pub async fn list_instruments(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<InstrumentDto>>> {
    let rid = req_id(&headers);
    let _ = require_auth(&state, &headers, &rid).await?;
    let list = state
        .oms
        .aggregator()
        .instruments()
        .await
        .into_iter()
        .map(|i| InstrumentDto {
            symbol: i.symbol.to_string(),
            base_currency: i.base_currency,
            quote_currency: i.quote_currency,
            digits: i.digits,
            pip_size: i.pip_size,
            contract_size: i.contract_size,
            min_lot: i.min_lot,
            max_lot: i.max_lot,
            lot_step: i.lot_step,
            markup_points: i.markup_points,
            swap_long: i.swap_long,
            swap_short: i.swap_short,
            trading_enabled: i.trading_enabled,
        })
        .collect();
    Ok(Json(list))
}

#[utoipa::path(
    get,
    path = "/api/v1/quotes",
    responses((status = 200, description = "Latest aggregated quotes", body = [QuoteDto])),
    tag = "MarketData"
)]
pub async fn list_quotes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<QuoteDto>>> {
    let rid = req_id(&headers);
    let _ = require_auth(&state, &headers, &rid).await?;
    let quotes = state
        .oms
        .aggregator()
        .all_quotes()
        .await
        .iter()
        .map(quote_to_dto)
        .collect();
    Ok(Json(quotes))
}

#[derive(Debug, Deserialize)]
pub struct CandlesQuery {
    pub symbol: String,
    #[serde(default = "default_tf")]
    pub timeframe: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_tf() -> String {
    "M1".to_string()
}

fn default_limit() -> usize {
    120
}

#[utoipa::path(
    get,
    path = "/api/v1/candles",
    params(
        ("symbol" = String, Query, description = "Instrument symbol e.g. EURUSD"),
        ("timeframe" = String, Query, description = "M1, M5, M15, H1, H4, D1"),
        ("limit" = Option<usize>, Query, description = "Number of candles")
    ),
    responses((status = 200, description = "OHLCV candles", body = [CandleDto])),
    tag = "MarketData"
)]
pub async fn list_candles(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<CandlesQuery>,
) -> ApiResult<Json<Vec<CandleDto>>> {
    let rid = req_id(&headers);
    let _ = require_auth(&state, &headers, &rid).await?;
    let sym = Symbol::new(&q.symbol).map_err(|e| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "INVALID_SYMBOL",
            e.to_string(),
            &rid,
        )
    })?;
    let tf = Timeframe::parse(&q.timeframe).ok_or_else(|| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "INVALID_TIMEFRAME",
            "timeframe must be one of M1, M5, M15, H1, H4, D1",
            &rid,
        )
    })?;
    let out = state
        .oms
        .aggregator()
        .candles(&sym, tf, q.limit)
        .await
        .into_iter()
        .map(|c| CandleDto {
            symbol: c.symbol.to_string(),
            timeframe: q.timeframe.to_ascii_uppercase(),
            open_time: c.open_time,
            open: c.open,
            high: c.high,
            low: c.low,
            close: c.close,
            volume: c.volume,
        })
        .collect();
    Ok(Json(out))
}

#[utoipa::path(
    post,
    path = "/api/v1/orders/preview",
    request_body = OrderPreviewRequest,
    responses((status = 200, description = "Margin & cost preview", body = OrderPreviewResponse)),
    tag = "Orders"
)]
pub async fn preview_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<OrderPreviewRequest>,
) -> ApiResult<Json<OrderPreviewResponse>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let sym = Symbol::new(&body.symbol).map_err(|e| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "INVALID_SYMBOL",
            e.to_string(),
            &rid,
        )
    })?;
    let side = parse_side(&body.side, &rid)?;
    let order_type = parse_order_type(&body.order_type, &rid)?;

    match state
        .oms
        .preview_order(
            &claims.account_id,
            &sym,
            side,
            order_type,
            body.volume,
            body.price,
        )
        .await
    {
        Ok(res) => Ok(Json(OrderPreviewResponse {
            symbol: sym.to_string(),
            estimated_price: res.estimated_price,
            required_margin: res.required_margin,
            free_margin_after: res.free_margin_after,
            estimated_commission: res.estimated_commission,
            allowed: true,
            reject_reason: None,
        })),
        Err(OmsError::RiskRejected(reason)) => Ok(Json(OrderPreviewResponse {
            symbol: sym.to_string(),
            estimated_price: Decimal::ZERO,
            required_margin: Decimal::ZERO,
            free_margin_after: Decimal::ZERO,
            estimated_commission: Decimal::ZERO,
            allowed: false,
            reject_reason: Some(reason.to_string()),
        })),
        Err(e) => Err(map_oms_err(e, &rid)),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/orders",
    params(("Idempotency-Key" = String, Header, description = "Unique idempotency key per order intent")),
    request_body = PlaceOrderRequest,
    responses(
        (status = 202, description = "Order accepted by OMS", body = PlaceOrderAcceptedResponse),
        (status = 422, description = "Risk check rejected", body = ApiErrorBody)
    ),
    tag = "Orders"
)]
pub async fn place_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PlaceOrderRequest>,
) -> ApiResult<(StatusCode, Json<PlaceOrderAcceptedResponse>)> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let idem_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            err_resp(
                StatusCode::BAD_REQUEST,
                "MISSING_IDEMPOTENCY_KEY",
                "Idempotency-Key header is required",
                &rid,
            )
        })?
        .to_string();

    let sym = Symbol::new(&body.symbol).map_err(|e| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "INVALID_SYMBOL",
            e.to_string(),
            &rid,
        )
    })?;
    let side = parse_side(&body.side, &rid)?;
    let order_type = parse_order_type(&body.order_type, &rid)?;
    let tif = parse_tif(&body.time_in_force, &rid)?;

    let order = state
        .oms
        .submit_order(SubmitOrderCommand {
            account_id: claims.account_id,
            idempotency_key: idem_key,
            symbol: sym,
            side,
            order_type,
            time_in_force: tif,
            volume: body.volume,
            limit_price: body.limit_price,
            stop_price: body.stop_price,
            stop_loss: body.stop_loss,
            take_profit: body.take_profit,
            max_slippage_points: body.max_slippage_points,
        })
        .await
        .map_err(|e| map_oms_err(e, &rid))?;

    Ok((
        StatusCode::ACCEPTED,
        Json(PlaceOrderAcceptedResponse {
            order_id: order.id.as_str().to_string(),
            status: order.status.to_string(),
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/orders",
    responses((status = 200, description = "Order history", body = [OrderDto])),
    tag = "Orders"
)]
pub async fn list_orders(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<OrderDto>>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let orders = state
        .oms
        .list_orders(&claims.account_id)
        .await
        .iter()
        .map(order_to_dto)
        .collect();
    Ok(Json(orders))
}

#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}",
    params(("id" = String, Path, description = "Order ID")),
    responses(
        (status = 200, description = "Order details", body = OrderDto),
        (status = 404, description = "Not found", body = ApiErrorBody)
    ),
    tag = "Orders"
)]
pub async fn get_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<OrderDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let order = state
        .oms
        .get_order(&claims.account_id, &id)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    Ok(Json(order_to_dto(&order)))
}

#[utoipa::path(
    patch,
    path = "/api/v1/orders/{id}",
    params(("id" = String, Path, description = "Order ID")),
    request_body = ModifyOrderRequest,
    responses((status = 200, description = "Order modified", body = OrderDto)),
    tag = "Orders"
)]
pub async fn modify_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ModifyOrderRequest>,
) -> ApiResult<Json<OrderDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let order = state
        .oms
        .modify_order(
            &claims.account_id,
            &id,
            body.limit_price,
            body.stop_price,
            body.stop_loss,
            body.take_profit,
        )
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    Ok(Json(order_to_dto(&order)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/orders/{id}",
    params(("id" = String, Path, description = "Order ID")),
    responses((status = 200, description = "Order cancelled", body = OrderDto)),
    tag = "Orders"
)]
pub async fn cancel_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<OrderDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let order = state
        .oms
        .cancel_order(&claims.account_id, &id)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    Ok(Json(order_to_dto(&order)))
}

async fn map_positions(state: &AppState, raw: Vec<forexpro_domain::Position>) -> Vec<PositionDto> {
    let mut out = Vec::with_capacity(raw.len());
    for p in &raw {
        out.push(build_position_dto(&state.oms, p).await);
    }
    out
}

#[utoipa::path(
    get,
    path = "/api/v1/positions",
    responses((status = 200, description = "Open positions with live P&L", body = [PositionDto])),
    tag = "Positions"
)]
pub async fn list_positions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<PositionDto>>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let raw = state.oms.list_positions(&claims.account_id, true).await;
    Ok(Json(map_positions(&state, raw).await))
}

#[utoipa::path(
    patch,
    path = "/api/v1/positions/{id}",
    params(("id" = String, Path, description = "Position ID")),
    request_body = ModifyPositionRequest,
    responses((status = 200, description = "Position SL/TP updated", body = PositionDto)),
    tag = "Positions"
)]
pub async fn modify_position(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ModifyPositionRequest>,
) -> ApiResult<Json<PositionDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let pos = state
        .oms
        .modify_position(&claims.account_id, &id, body.stop_loss, body.take_profit)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    let mapped = map_positions(&state, vec![pos]).await;
    mapped.into_iter().next().map(Json).ok_or_else(|| {
        err_resp(
            StatusCode::INTERNAL_SERVER_ERROR,
            "MAP_ERR",
            "position map error",
            &rid,
        )
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/positions/{id}/close",
    params(("id" = String, Path, description = "Position ID")),
    request_body = ClosePositionRequest,
    responses((status = 202, description = "Close order accepted", body = PlaceOrderAcceptedResponse)),
    tag = "Positions"
)]
pub async fn close_position(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ClosePositionRequest>,
) -> ApiResult<(StatusCode, Json<PlaceOrderAcceptedResponse>)> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let order = state
        .oms
        .close_position(&claims.account_id, &id, body.volume)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    Ok((
        StatusCode::ACCEPTED,
        Json(PlaceOrderAcceptedResponse {
            order_id: order.id.as_str().to_string(),
            status: order.status.to_string(),
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/account",
    responses((status = 200, description = "Account summary", body = AccountSummaryDto)),
    tag = "Account"
)]
pub async fn get_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<AccountSummaryDto>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let summary = build_account_summary_dto(&state.oms, &claims.account_id)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;
    Ok(Json(summary))
}

#[utoipa::path(
    get,
    path = "/api/v1/history",
    responses((status = 200, description = "Trade execution history", body = [ExecutionDto])),
    tag = "Account"
)]
pub async fn get_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<ExecutionDto>>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let execs = state
        .oms
        .list_executions(&claims.account_id)
        .await
        .into_iter()
        .map(|e| ExecutionDto {
            id: e.id.as_str().to_string(),
            order_id: e.order_id.as_str().to_string(),
            symbol: e.symbol.to_string(),
            side: e.side.to_string(),
            volume: e.volume,
            price: e.price,
            commission: e.commission,
            executed_at: e.executed_at,
        })
        .collect();
    Ok(Json(execs))
}

#[utoipa::path(
    get,
    path = "/api/v1/statements",
    responses((status = 200, description = "Account statement summary", body = StatementResponse)),
    tag = "Account"
)]
pub async fn get_statements(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<StatementResponse>> {
    let rid = req_id(&headers);
    let claims = require_auth(&state, &headers, &rid).await?;
    let account = build_account_summary_dto(&state.oms, &claims.account_id)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;

    let all_pos = state.oms.list_positions(&claims.account_id, false).await;
    let closed_raw: Vec<_> = all_pos
        .into_iter()
        .filter(|p| p.status == forexpro_domain::PositionStatus::Closed)
        .collect();
    let closed_positions = map_positions(&state, closed_raw).await;

    let executions = state
        .oms
        .list_executions(&claims.account_id)
        .await
        .into_iter()
        .map(|e| ExecutionDto {
            id: e.id.as_str().to_string(),
            order_id: e.order_id.as_str().to_string(),
            symbol: e.symbol.to_string(),
            side: e.side.to_string(),
            volume: e.volume,
            price: e.price,
            commission: e.commission,
            executed_at: e.executed_at,
        })
        .collect();

    Ok(Json(StatementResponse {
        account,
        closed_positions,
        executions,
        generated_at: Utc::now(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/overview",
    responses((status = 200, description = "Admin risk & LP overview", body = AdminOverviewDto)),
    tag = "Admin"
)]
pub async fn admin_overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<AdminOverviewDto>> {
    let rid = req_id(&headers);
    let _claims = require_admin(&state, &headers, &rid).await?;
    let risk_cfg = state.oms.risk().config().await;
    let lp_metrics = state.oms.router().snapshot_metrics().await;
    let instruments: Vec<String> = state
        .oms
        .aggregator()
        .instruments()
        .await
        .into_iter()
        .map(|i| i.symbol.to_string())
        .collect();

    let lp_statuses = lp_metrics
        .into_iter()
        .map(|m| LpStatusDto {
            fill_ratio_pct: format!("{:.1}", m.fill_ratio() * 100.0),
            lp_id: m.lp_id,
            connected: m.connected,
            avg_latency_ms: m.avg_latency_ms,
            active_symbols: instruments.clone(),
        })
        .collect();

    let mut exp_map: HashMap<String, (Decimal, Decimal)> = HashMap::new();
    for pos in state.oms.list_all_open_positions().await {
        let entry = exp_map
            .entry(pos.symbol.to_string())
            .or_insert((Decimal::ZERO, Decimal::ZERO));
        match pos.side {
            Side::Buy => entry.0 += pos.volume,
            Side::Sell => entry.1 += pos.volume,
        }
    }
    let mut symbol_exposure: Vec<SymbolExposureDto> = exp_map
        .into_iter()
        .map(|(sym, (buy, sell))| SymbolExposureDto {
            symbol: sym,
            net_lots: (buy - sell).to_string(),
            buy_lots: buy.to_string(),
            sell_lots: sell.to_string(),
        })
        .collect();
    symbol_exposure.sort_by(|a, b| a.symbol.cmp(&b.symbol));

    Ok(Json(AdminOverviewDto {
        environment: state.environment.clone(),
        global_kill_switch: risk_cfg.global_kill_switch,
        max_total_exposure_lots: risk_cfg.max_total_exposure_lots.to_string(),
        max_price_deviation_points: risk_cfg.max_price_deviation_points,
        max_orders_per_minute: risk_cfg.max_orders_per_minute,
        stale_quote_max_age_ms: risk_cfg.stale_quote_max_age_ms,
        lp_statuses,
        symbol_exposure,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/kill-switch",
    request_body = KillSwitchRequest,
    responses((status = 200, description = "Kill switch updated", body = AdminOverviewDto)),
    tag = "Admin"
)]
pub async fn admin_kill_switch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<KillSwitchRequest>,
) -> ApiResult<Json<AdminOverviewDto>> {
    let rid = req_id(&headers);
    let claims = require_admin(&state, &headers, &rid).await?;
    state.oms.risk().set_kill_switch(body.enabled).await;
    state
        .record_audit(
            Some(&claims),
            if body.enabled {
                "KILL_SWITCH_ENABLED"
            } else {
                "KILL_SWITCH_DISABLED"
            },
            "risk_engine",
            None,
            serde_json::json!({ "reason": body.reason }),
        )
        .await;
    admin_overview(State(state), headers).await
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/instruments/{symbol}",
    params(("symbol" = String, Path, description = "Instrument symbol")),
    request_body = UpdateInstrumentAdminRequest,
    responses((status = 200, description = "Instrument updated", body = InstrumentDto)),
    tag = "Admin"
)]
pub async fn admin_update_instrument(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(symbol): Path<String>,
    Json(body): Json<UpdateInstrumentAdminRequest>,
) -> ApiResult<Json<InstrumentDto>> {
    let rid = req_id(&headers);
    let claims = require_admin(&state, &headers, &rid).await?;
    let sym = Symbol::new(&symbol).map_err(|e| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "INVALID_SYMBOL",
            e.to_string(),
            &rid,
        )
    })?;
    let mut inst = state
        .oms
        .aggregator()
        .get_instrument(&sym)
        .await
        .ok_or_else(|| {
            err_resp(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                "Instrument not found",
                &rid,
            )
        })?;

    if let Some(enabled) = body.trading_enabled {
        inst.trading_enabled = enabled;
    }
    if let Some(markup) = body.markup_points {
        inst.markup_points = markup.max(0);
    }
    if let Some(max_lot) = body.max_lot {
        if max_lot <= Decimal::ZERO || max_lot < inst.min_lot {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "INVALID_MAX_LOT",
                format!("max_lot must be positive and >= min_lot ({})", inst.min_lot),
                &rid,
            ));
        }
        inst.max_lot = max_lot;
    }
    state.oms.aggregator().update_instrument(inst.clone()).await;
    state
        .record_audit(
            Some(&claims),
            "UPDATE_INSTRUMENT",
            "instrument",
            Some(sym.to_string()),
            serde_json::json!({
                "trading_enabled": inst.trading_enabled,
                "markup_points": inst.markup_points,
                "max_lot": inst.max_lot.to_string(),
            }),
        )
        .await;

    Ok(Json(InstrumentDto {
        symbol: inst.symbol.to_string(),
        base_currency: inst.base_currency,
        quote_currency: inst.quote_currency,
        digits: inst.digits,
        pip_size: inst.pip_size,
        contract_size: inst.contract_size,
        min_lot: inst.min_lot,
        max_lot: inst.max_lot,
        lot_step: inst.lot_step,
        markup_points: inst.markup_points,
        swap_long: inst.swap_long,
        swap_short: inst.swap_short,
        trading_enabled: inst.trading_enabled,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/audit-log",
    responses((status = 200, description = "Audit log entries", body = [AuditLogDto])),
    tag = "Admin"
)]
pub async fn admin_audit_log(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<AuditLogDto>>> {
    let rid = req_id(&headers);
    let _claims = require_admin(&state, &headers, &rid).await?;
    let mut entries: Vec<AuditLogDto> = state
        .audit_log
        .read()
        .await
        .iter()
        .map(|a| AuditLogDto {
            id: a.id,
            actor_user_id: a.actor_user_id.as_ref().map(|u| u.as_str().to_string()),
            action: a.action.clone(),
            target_type: a.target_type.clone(),
            target_id: a.target_id.clone(),
            details_json: a.details_json.clone(),
            created_at: a.created_at,
        })
        .collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.id));
    Ok(Json(entries))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/risk-limits",
    request_body = UpdateRiskLimitsRequest,
    responses((status = 200, description = "Global risk limits updated", body = AdminOverviewDto)),
    tag = "Admin"
)]
pub async fn admin_update_risk_limits(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UpdateRiskLimitsRequest>,
) -> ApiResult<Json<AdminOverviewDto>> {
    let rid = req_id(&headers);
    let claims = require_admin(&state, &headers, &rid).await?;
    let mut cfg = state.oms.risk().config().await;

    if let Some(max_exp) = body.max_total_exposure_lots {
        if max_exp <= Decimal::ZERO {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "INVALID_RISK_LIMIT",
                "max_total_exposure_lots must be greater than 0",
                &rid,
            ));
        }
        cfg.max_total_exposure_lots = max_exp;
    }
    if let Some(dev) = body.max_price_deviation_points {
        if dev <= 0 {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "INVALID_RISK_LIMIT",
                "max_price_deviation_points must be greater than 0",
                &rid,
            ));
        }
        cfg.max_price_deviation_points = dev;
    }
    if let Some(rate) = body.max_orders_per_minute {
        if rate == 0 {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "INVALID_RISK_LIMIT",
                "max_orders_per_minute must be greater than 0",
                &rid,
            ));
        }
        cfg.max_orders_per_minute = rate;
    }
    if let Some(stale) = body.stale_quote_max_age_ms {
        if stale < 200 {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "INVALID_RISK_LIMIT",
                "stale_quote_max_age_ms must be at least 200 ms",
                &rid,
            ));
        }
        cfg.stale_quote_max_age_ms = stale;
    }

    state.oms.risk().update_config(cfg.clone()).await;
    state
        .record_audit(
            Some(&claims),
            "UPDATE_RISK_LIMITS",
            "risk_engine",
            None,
            serde_json::json!({
                "max_total_exposure_lots": cfg.max_total_exposure_lots.to_string(),
                "max_price_deviation_points": cfg.max_price_deviation_points,
                "max_orders_per_minute": cfg.max_orders_per_minute,
                "stale_quote_max_age_ms": cfg.stale_quote_max_age_ms,
            }),
        )
        .await;

    admin_overview(State(state), headers).await
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/positions",
    responses((status = 200, description = "All open positions across accounts", body = [AdminPositionDto])),
    tag = "Admin"
)]
pub async fn admin_list_positions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<AdminPositionDto>>> {
    let rid = req_id(&headers);
    let _claims = require_admin(&state, &headers, &rid).await?;
    let mut raw = state.oms.list_all_open_positions().await;
    raw.sort_by_key(|p| std::cmp::Reverse(p.opened_at));

    let mut out = Vec::with_capacity(raw.len());
    for p in &raw {
        let dto = build_position_dto(&state.oms, p).await;
        out.push(AdminPositionDto {
            id: dto.id,
            account_id: p.account_id.as_str().to_string(),
            symbol: dto.symbol,
            side: dto.side,
            volume: dto.volume,
            open_price: dto.open_price,
            current_price: dto.current_price,
            stop_loss: dto.stop_loss,
            take_profit: dto.take_profit,
            unrealized_pnl: dto.unrealized_pnl,
            opened_at: dto.opened_at,
        });
    }
    Ok(Json(out))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/positions/{id}/close",
    params(("id" = String, Path, description = "Position ID to force-close")),
    responses(
        (status = 202, description = "Admin force close accepted", body = PlaceOrderAcceptedResponse),
        (status = 404, description = "Position not found", body = ApiErrorBody)
    ),
    tag = "Admin"
)]
pub async fn admin_force_close_position(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<PlaceOrderAcceptedResponse>)> {
    let rid = req_id(&headers);
    let claims = require_admin(&state, &headers, &rid).await?;
    let pos = state
        .oms
        .list_all_open_positions()
        .await
        .into_iter()
        .find(|p| p.id.as_str() == id)
        .ok_or_else(|| {
            err_resp(
                StatusCode::NOT_FOUND,
                "POSITION_NOT_FOUND",
                format!("Open position {id} not found"),
                &rid,
            )
        })?;

    let order = state
        .oms
        .close_position(pos.account_id.as_str(), pos.id.as_str(), None)
        .await
        .map_err(|e| map_oms_err(e, &rid))?;

    state
        .record_audit(
            Some(&claims),
            "ADMIN_FORCE_CLOSE",
            "position",
            Some(id),
            serde_json::json!({
                "account_id": pos.account_id.as_str(),
                "symbol": pos.symbol.to_string(),
                "volume": pos.volume.to_string(),
            }),
        )
        .await;

    Ok((
        StatusCode::ACCEPTED,
        Json(PlaceOrderAcceptedResponse {
            order_id: order.id.as_str().to_string(),
            status: order.status.to_string(),
        }),
    ))
}
