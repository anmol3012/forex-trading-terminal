#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tauri::{ipc::Channel, State};
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;

struct TauriApiState {
    http: reqwest::Client,
    api_base: RwLock<String>,
    access_token: RwLock<Option<String>>,
    ws_stop_tx: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum StreamBatchPayload {
    QuoteBatch { quotes: Vec<serde_json::Value> },
    Event { envelope: serde_json::Value },
    Status { connected: bool, message: String },
}

#[tauri::command]
async fn set_session_credentials(
    state: State<'_, Arc<TauriApiState>>,
    api_base: String,
    access_token: Option<String>,
) -> Result<(), String> {
    *state.api_base.write().await = api_base.trim_end_matches('/').to_string();
    *state.access_token.write().await = access_token;
    Ok(())
}

#[tauri::command]
async fn api_request(
    state: State<'_, Arc<TauriApiState>>,
    method: String,
    path: String,
    body: Option<serde_json::Value>,
    idempotency_key: Option<String>,
) -> Result<serde_json::Value, String> {
    let base = state.api_base.read().await.clone();
    let url = format!("{base}/api/v1{path}");
    let parsed_method = reqwest::Method::from_bytes(method.to_ascii_uppercase().as_bytes())
        .map_err(|e| e.to_string())?;

    let mut req = state.http.request(parsed_method, &url);
    if let Some(tok) = state.access_token.read().await.as_ref() {
        req = req.bearer_auth(tok);
    }
    if let Some(idem) = idempotency_key {
        req = req.header("Idempotency-Key", idem);
    }
    if let Some(payload) = body {
        req = req.json(&payload);
    }

    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        return Ok(serde_json::json!({ "status": status.as_u16() }));
    }
    let json: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({ "raw": text }));
    if !status.is_success() {
        return Err(json.to_string());
    }
    Ok(json)
}

#[tauri::command]
async fn start_quote_stream(
    state: State<'_, Arc<TauriApiState>>,
    symbols: Vec<String>,
    last_seq: Option<u64>,
    on_event: Channel<StreamBatchPayload>,
) -> Result<(), String> {
    if let Some(prev_stop) = state.ws_stop_tx.lock().await.take() {
        let _ = prev_stop.send(());
    }

    let base = state.api_base.read().await.clone();
    let token = state
        .access_token
        .read()
        .await
        .clone()
        .ok_or_else(|| "missing access token".to_string())?;

    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base
    };

    let ws_url = match last_seq {
        Some(seq) => format!("{ws_base}/api/v1/ws?token={token}&last_seq={seq}"),
        None => format!("{ws_base}/api/v1/ws?token={token}"),
    };
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    *state.ws_stop_tx.lock().await = Some(stop_tx);

    tokio::spawn(async move {
        let Ok((ws_stream, _)) = tokio_tungstenite::connect_async(&ws_url).await else {
            let _ = on_event.send(StreamBatchPayload::Status {
                connected: false,
                message: "WebSocket connection failed".to_string(),
            });
            return;
        };

        let _ = on_event.send(StreamBatchPayload::Status {
            connected: true,
            message: "Connected".to_string(),
        });

        let (mut write, mut read) = ws_stream.split();
        let sub_msg = serde_json::json!({
            "op": "subscribe",
            "symbols": symbols,
            "max_rate_ms": 50
        });
        let _ = write.send(Message::Text(sub_msg.to_string())).await;

        let mut pending_quotes: HashMap<String, serde_json::Value> = HashMap::new();
        let mut flush_tick = tokio::time::interval(Duration::from_millis(50));

        loop {
            tokio::select! {
                _ = &mut stop_rx => {
                    let _ = write.close().await;
                    break;
                }
                _ = flush_tick.tick() => {
                    if !pending_quotes.is_empty() {
                        let batch: Vec<serde_json::Value> = pending_quotes.drain().map(|(_, v)| v).collect();
                        let _ = on_event.send(StreamBatchPayload::QuoteBatch { quotes: batch });
                    }
                }
                msg = read.next() => {
                    match msg {
                        Some(Ok(Message::Text(txt))) => {
                            if let Ok(env) = serde_json::from_str::<serde_json::Value>(&txt) {
                                let typ = env.get("type").and_then(|v| v.as_str()).unwrap_or_default();
                                if typ == "quote.updated" {
                                    if let Some(data) = env.get("data").cloned() {
                                        if let Some(sym) = data.get("symbol").and_then(|v| v.as_str()) {
                                            pending_quotes.insert(sym.to_string(), data);
                                        }
                                    }
                                } else {
                                    let _ = on_event.send(StreamBatchPayload::Event { envelope: env });
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            let _ = on_event.send(StreamBatchPayload::Status {
                                connected: false,
                                message: "Disconnected from stream".to_string(),
                            });
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
    });

    Ok(())
}

fn main() {
    let state = Arc::new(TauriApiState {
        http: reqwest::Client::new(),
        api_base: RwLock::new("http://127.0.0.1:8080".to_string()),
        access_token: RwLock::new(None),
        ws_stop_tx: Mutex::new(None),
    });

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            set_session_credentials,
            api_request,
            start_quote_stream
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            tracing::error!(error = %e, "failed to run Tauri terminal");
        });
}
