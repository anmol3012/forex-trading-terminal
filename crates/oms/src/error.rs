use forexpro_domain::DomainError;
use forexpro_lp_core::LpError;
use forexpro_risk::RiskRejectReason;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OmsError {
    #[error("risk check rejected: {0}")]
    RiskRejected(#[from] RiskRejectReason),

    #[error("domain error: {0}")]
    Domain(#[from] DomainError),

    #[error("LP routing error: {0}")]
    Lp(#[from] LpError),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid request: {0}")]
    InvalidRequest(String),

    #[error("conflict: {0}")]
    Conflict(String),
}

impl OmsError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::RiskRejected(r) => r.code(),
            Self::Domain(_) => "DOMAIN_ERROR",
            Self::Lp(_) => "LP_ERROR",
            Self::NotFound(_) => "NOT_FOUND",
            Self::InvalidRequest(_) => "INVALID_REQUEST",
            Self::Conflict(_) => "CONFLICT",
        }
    }
}
