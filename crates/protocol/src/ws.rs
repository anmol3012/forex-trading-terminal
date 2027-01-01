use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WsClientMessage {
    Subscribe {
        symbols: Vec<String>,
        #[serde(default = "default_rate_ms")]
        max_rate_ms: u64,
        #[serde(default)]
        last_seq: Option<u64>,
    },
    Ping {
        ts: DateTime<Utc>,
    },
}

fn default_rate_ms() -> u64 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WsEnvelope {
    #[serde(rename = "type")]
    pub msg_type: String,
    pub seq: u64,
    pub ts: DateTime<Utc>,
    pub data: serde_json::Value,
}

impl WsEnvelope {
    pub fn new(msg_type: impl Into<String>, seq: u64, data: serde_json::Value) -> Self {
        Self {
            msg_type: msg_type.into(),
            seq,
            ts: Utc::now(),
            data,
        }
    }
}
