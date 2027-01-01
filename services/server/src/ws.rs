use crate::state::{
    build_account_summary_dto, build_position_dto, order_to_dto, quote_to_dto, AppState,
};
use axum::{
    extract::{
        ws::{rejection::WebSocketUpgradeRejection, Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use forexpro_protocol::{ApiErrorBody, WsClientMessage, WsEnvelope};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub token: Option<String>,
    pub last_seq: Option<u64>,
}

pub async fn ws_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> impl IntoResponse {
    let request_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| format!("req_{}", Uuid::new_v4().simple()));

    let bearer = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::to_string)
        .or(query.token);

    let Some(token) = bearer else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(ApiErrorBody::new(
                "UNAUTHORIZED",
                "Missing Bearer token for WebSocket connection",
                request_id,
            )),
        )
            .into_response();
    };

    let Ok(claims) = state.auth.verify_access_token(&token).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(ApiErrorBody::new(
                "INVALID_TOKEN",
                "Invalid or expired WebSocket token",
                request_id,
            )),
        )
            .into_response();
    };

    let ws = match ws {
        Ok(ws) => ws,
        Err(err) => return err.into_response(),
    };

    ws.on_upgrade(move |socket| handle_socket(socket, state, claims.account_id, query.last_seq))
}

async fn send_snapshot(
    sender: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    state: &Arc<AppState>,
    account_id: &str,
) -> Result<(), ()> {
    let seq = state.current_seq();
    let quotes: Vec<_> = state
        .oms
        .aggregator()
        .all_quotes()
        .await
        .iter()
        .map(quote_to_dto)
        .collect();
    let orders: Vec<_> = state
        .oms
        .list_orders(account_id)
        .await
        .iter()
        .map(order_to_dto)
        .collect();

    let raw_positions = state.oms.list_positions(account_id, true).await;
    let mut positions = Vec::with_capacity(raw_positions.len());
    for p in &raw_positions {
        positions.push(build_position_dto(&state.oms, p).await);
    }

    let account = build_account_summary_dto(&state.oms, account_id).await.ok();

    let env = WsEnvelope::new(
        "snapshot",
        seq,
        serde_json::json!({
            "quotes": quotes,
            "orders": orders,
            "positions": positions,
            "account": account,
        }),
    );
    let txt = serde_json::to_string(&env).map_err(|_| ())?;
    sender.send(Message::Text(txt)).await.map_err(|_| ())
}

async fn handle_socket(
    socket: WebSocket,
    state: Arc<AppState>,
    account_id: String,
    initial_last_seq: Option<u64>,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.ws_tx.subscribe();

    let mut subscribed_symbols: Option<HashSet<String>> = None;
    let mut max_rate_ms: u64 = 50;
    let mut last_sent_by_sym: HashMap<String, Instant> = HashMap::new();

    if let Some(last_seq) = initial_last_seq {
        match replay_or_snapshot(&state, &account_id, last_seq).await {
            Some(msgs) => {
                for m in msgs {
                    if let Ok(txt) = serde_json::to_string(&m) {
                        if sender.send(Message::Text(txt)).await.is_err() {
                            return;
                        }
                    }
                }
            }
            None => {
                if send_snapshot(&mut sender, &state, &account_id)
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
    } else if send_snapshot(&mut sender, &state, &account_id)
        .await
        .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            biased;
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(txt))) => {
                        match serde_json::from_str::<WsClientMessage>(&txt) {
                            Ok(WsClientMessage::Subscribe { symbols, max_rate_ms: rate, last_seq }) => {
                                if symbols.is_empty() {
                                    subscribed_symbols = None;
                                } else {
                                    subscribed_symbols = Some(symbols.into_iter().map(|s| s.to_ascii_uppercase()).collect());
                                }
                                max_rate_ms = rate.clamp(25, 5000);
                                if let Some(ls) = last_seq {
                                    match replay_or_snapshot(&state, &account_id, ls).await {
                                        Some(msgs) => {
                                            for m in msgs {
                                                if let Some(ref filter) = subscribed_symbols {
                                                    if m.msg_type == "quote.updated" {
                                                        if let Some(sym) = m.data.get("symbol").and_then(|v| v.as_str()) {
                                                            if !filter.contains(sym) {
                                                                continue;
                                                            }
                                                        }
                                                    }
                                                }
                                                if let Ok(t) = serde_json::to_string(&m) {
                                                    let _ = sender.send(Message::Text(t)).await;
                                                }
                                            }
                                        }
                                        None => {
                                            let _ = send_snapshot(&mut sender, &state, &account_id).await;
                                        }
                                    }
                                }
                            }
                            Ok(WsClientMessage::Ping { .. }) => {
                                let seq = state.current_seq();
                                let pong = WsEnvelope::new("pong", seq, serde_json::json!({ "ts": Utc::now() }));
                                if let Ok(t) = serde_json::to_string(&pong) {
                                    if sender.send(Message::Text(t)).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Err(err) => {
                                let seq = state.current_seq();
                                let err_body = ApiErrorBody::new(
                                    "INVALID_WS_MESSAGE",
                                    format!("Malformed WebSocket message: {err}"),
                                    format!("ws_{}", Uuid::new_v4().simple()),
                                );
                                if let Ok(data) = serde_json::to_value(&err_body) {
                                    let env = WsEnvelope::new("error", seq, data);
                                    if let Ok(t) = serde_json::to_string(&env) {
                                        if sender.send(Message::Text(t)).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            ev = rx.recv() => {
                match ev {
                    Ok(item) => {
                        if let Some(ref target_acc) = item.account_id {
                            if target_acc != &account_id {
                                continue;
                            }
                        }
                        let env = item.envelope;
                        if env.msg_type == "quote.updated" {
                            if let Some(sym) = env.data.get("symbol").and_then(|v| v.as_str()) {
                                if let Some(ref filter) = subscribed_symbols {
                                    if !filter.contains(sym) {
                                        continue;
                                    }
                                }
                                let now = Instant::now();
                                if let Some(prev) = last_sent_by_sym.get(sym) {
                                    if now.duration_since(*prev).as_millis() < u128::from(max_rate_ms) {
                                        continue;
                                    }
                                }
                                last_sent_by_sym.insert(sym.to_string(), now);
                            }
                        }
                        if let Ok(txt) = serde_json::to_string(&env) {
                            if sender.send(Message::Text(txt)).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if send_snapshot(&mut sender, &state, &account_id).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

async fn replay_or_snapshot(
    state: &AppState,
    account_id: &str,
    last_seq: u64,
) -> Option<Vec<WsEnvelope>> {
    let replay = state.ws_replay.read().await;
    let first_seq = replay.front()?.envelope.seq;
    if last_seq.saturating_add(1) < first_seq {
        // Gap too large; caller should send a fresh snapshot
        return None;
    }
    Some(
        replay
            .iter()
            .filter(|item| {
                item.envelope.seq > last_seq
                    && item.account_id.as_ref().is_none_or(|acc| acc == account_id)
            })
            .map(|item| item.envelope.clone())
            .collect(),
    )
}
