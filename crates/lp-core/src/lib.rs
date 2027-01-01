use chrono::{DateTime, Utc};
use forexpro_domain::{OrderType, RawQuote, Side, Symbol, TimeInForce};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;
use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClOrdId(pub String);

impl ClOrdId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClOrdId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LpOrder {
    pub cl_ord_id: ClOrdId,
    pub symbol: Symbol,
    pub side: Side,
    pub order_type: OrderType,
    pub time_in_force: TimeInForce,
    pub volume: Decimal,
    pub limit_price: Option<Decimal>,
    pub stop_price: Option<Decimal>,
    pub max_slippage_points: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LpEvent {
    Connected {
        lp_id: String,
    },
    Disconnected {
        lp_id: String,
        reason: String,
    },
    Quote(RawQuote),
    OrderAccepted {
        lp_id: String,
        cl_ord_id: ClOrdId,
        lp_order_id: String,
        ts: DateTime<Utc>,
    },
    OrderPartiallyFilled {
        lp_id: String,
        cl_ord_id: ClOrdId,
        lp_exec_id: String,
        fill_volume: Decimal,
        fill_price: Decimal,
        leaves_volume: Decimal,
        ts: DateTime<Utc>,
    },
    OrderFilled {
        lp_id: String,
        cl_ord_id: ClOrdId,
        lp_exec_id: String,
        fill_volume: Decimal,
        fill_price: Decimal,
        ts: DateTime<Utc>,
    },
    OrderRejected {
        lp_id: String,
        cl_ord_id: ClOrdId,
        reason: String,
        ts: DateTime<Utc>,
    },
    OrderCancelled {
        lp_id: String,
        cl_ord_id: ClOrdId,
        ts: DateTime<Utc>,
    },
    OrderStatusUnknown {
        lp_id: String,
        cl_ord_id: ClOrdId,
        reason: String,
        ts: DateTime<Utc>,
    },
}

#[derive(Debug, Error, Clone)]
pub enum LpError {
    #[error("LP '{0}' is disconnected")]
    Disconnected(String),

    #[error("LP '{lp_id}' rejected subscription: {reason}")]
    SubscriptionFailed { lp_id: String, reason: String },

    #[error("LP '{lp_id}' order submission failed: {reason}")]
    OrderSubmitFailed { lp_id: String, reason: String },

    #[error("LP '{lp_id}' order not found: {cl_ord_id}")]
    OrderNotFound { lp_id: String, cl_ord_id: String },

    #[error("LP '{lp_id}' request timed out")]
    Timeout { lp_id: String },
}

#[async_trait::async_trait]
pub trait LiquidityProvider: Send + Sync {
    fn id(&self) -> &str;
    async fn connect(&self) -> Result<(), LpError>;
    async fn subscribe(&self, symbols: &[Symbol]) -> Result<(), LpError>;
    async fn send_order(&self, order: &LpOrder) -> Result<(), LpError>;
    async fn cancel_order(&self, id: &ClOrdId) -> Result<(), LpError>;
    async fn order_status(&self, id: &ClOrdId) -> Result<(), LpError>;
    fn events(&self) -> broadcast::Receiver<LpEvent>;
}
