use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid symbol: {0}")]
    InvalidSymbol(String),

    #[error("invalid {kind}: '{value}'")]
    InvalidIdentifier { kind: &'static str, value: String },

    #[error("invalid volume: {0}")]
    InvalidVolume(String),

    #[error("invalid price: {0}")]
    InvalidPrice(String),

    #[error("invalid order state transition from {from} to {to}")]
    InvalidStateTransition { from: String, to: String },

    #[error("calculation overflow in {0}")]
    ArithmeticOverflow(&'static str),

    #[error("division by zero in {0}")]
    DivisionByZero(&'static str),
}
