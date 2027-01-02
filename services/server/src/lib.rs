pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod openapi;
pub mod routes;
pub mod state;
pub mod ws;

use axum::{
    routing::{delete, get, patch, post},
    Json, Router,
};
use std::sync::Arc;
use tower_http::{
    cors::{Any, CorsLayer},
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};
use utoipa::OpenApi;

pub fn build_router(state: Arc<state::AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let v1 = Router::new()
        .route("/health", get(routes::readyz))
        // Auth & sessions
        .route("/auth/config", get(routes::auth_config))
        .route("/auth/login", post(routes::login))
        .route("/auth/register", post(routes::register))
        .route("/auth/google", post(routes::google_login))
        .route("/auth/2fa", post(routes::verify_2fa))
        .route("/auth/refresh", post(routes::refresh_token))
        .route("/auth/logout", post(routes::logout))
        .route("/me", get(routes::get_me))
        .route("/sessions", get(routes::list_sessions))
        .route("/sessions/:id", delete(routes::delete_session))
        .route("/devices/push-token", post(routes::register_push_token))
        // Market data
        .route("/instruments", get(routes::list_instruments))
        .route("/quotes", get(routes::list_quotes))
        .route("/candles", get(routes::list_candles))
        // Orders
        .route("/orders/preview", post(routes::preview_order))
        .route(
            "/orders",
            post(routes::place_order).get(routes::list_orders),
        )
        .route(
            "/orders/:id",
            get(routes::get_order)
                .patch(routes::modify_order)
                .delete(routes::cancel_order),
        )
        // Positions
        .route("/positions", get(routes::list_positions))
        .route("/positions/:id", patch(routes::modify_position))
        .route("/positions/:id/close", post(routes::close_position))
        // Account & reports
        .route("/account", get(routes::get_account))
        .route("/history", get(routes::get_history))
        .route("/statements", get(routes::get_statements))
        // Admin
        .route("/admin/overview", get(routes::admin_overview))
        .route("/admin/kill-switch", post(routes::admin_kill_switch))
        .route(
            "/admin/risk-limits",
            patch(routes::admin_update_risk_limits),
        )
        .route("/admin/positions", get(routes::admin_list_positions))
        .route(
            "/admin/positions/:id/close",
            post(routes::admin_force_close_position),
        )
        .route(
            "/admin/instruments/:symbol",
            patch(routes::admin_update_instrument),
        )
        .route("/admin/audit-log", get(routes::admin_audit_log))
        // WebSocket & OpenAPI
        .route("/ws", get(ws::ws_handler))
        .route(
            "/openapi.json",
            get(|| async { Json(openapi::ApiDoc::openapi()) }),
        );

    Router::new()
        .route("/healthz", get(routes::healthz))
        .route("/readyz", get(routes::readyz))
        .route("/metrics", get(routes::metrics_handler))
        .nest("/api/v1", v1)
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, LogFormat, StorageMode};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use forexpro_protocol::{
        LoginResponse, OrderDto, PlaceOrderAcceptedResponse, PositionDto, QuoteDto,
    };
    use std::time::Duration;
    use tower::ServiceExt;

    async fn test_app() -> Router {
        let cfg = AppConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            storage_mode: StorageMode::Memory,
            database_url: None,
            db_max_connections: 5,
            jwt_access_secret: "ephemeral-test-access-secret-32chars".to_string(),
            jwt_refresh_secret: "ephemeral-test-refresh-secret-32chars".to_string(),
            access_token_ttl_secs: 900,
            refresh_token_ttl_secs: 3600,
            trading_env: "DEMO".to_string(),
            log_format: LogFormat::Pretty,
            lp_sim_quote_interval_ms: 50,
            lp_sim_fill_delay_ms: 10,
            stale_quote_max_age_ms: 2000,
            rate_limit_orders_per_min: 120,
            google_client_id: None,
        };
        let state = state::AppState::bootstrap(&cfg, None, None).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        build_router(state)
    }

    async fn read_json<T: serde::de::DeserializeOwned>(
        resp: axum::response::Response,
    ) -> Result<T, Box<dyn std::error::Error>> {
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    #[tokio::test]
    async fn health_and_readiness_endpoints_report_demo() -> Result<(), Box<dyn std::error::Error>>
    {
        let app = test_app().await;
        for path in ["/healthz", "/readyz", "/api/v1/health"] {
            let req = Request::builder()
                .method("GET")
                .uri(path)
                .body(Body::empty())?;
            let resp = app.clone().oneshot(req).await?;
            assert_eq!(resp.status(), StatusCode::OK);
            let json: serde_json::Value = read_json(resp).await?;
            assert_eq!(json["environment"], "DEMO");
        }
        Ok(())
    }

    #[tokio::test]
    async fn full_api_trade_flow_works_without_desktop() -> Result<(), Box<dyn std::error::Error>> {
        let app = test_app().await;

        let login_req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"email":"trader@demo.forexpro.local","password":"DemoTrader#2026","device_name":"api-test","platform":"ios"}"#,
            ))?;
        let login_resp = app.clone().oneshot(login_req).await?;
        assert_eq!(login_resp.status(), StatusCode::OK);
        let login_data: LoginResponse = read_json(login_resp).await?;
        let token = login_data.access_token.ok_or("missing token")?;

        let quotes_req = Request::builder()
            .method("GET")
            .uri("/api/v1/quotes")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())?;
        let quotes_resp = app.clone().oneshot(quotes_req).await?;
        assert_eq!(quotes_resp.status(), StatusCode::OK);
        let quotes: Vec<QuoteDto> = read_json(quotes_resp).await?;
        assert!(!quotes.is_empty());

        let order_req = Request::builder()
            .method("POST")
            .uri("/api/v1/orders")
            .header("authorization", format!("Bearer {token}"))
            .header("idempotency-key", "test-idem-001")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"symbol":"EURUSD","side":"buy","type":"market","volume":"0.10","max_slippage_points":10,"stop_loss":"1.07000","take_profit":"1.10000"}"#,
            ))?;
        let order_resp = app.clone().oneshot(order_req).await?;
        assert_eq!(order_resp.status(), StatusCode::ACCEPTED);
        let accepted: PlaceOrderAcceptedResponse = read_json(order_resp).await?;

        tokio::time::sleep(Duration::from_millis(120)).await;

        let get_order_req = Request::builder()
            .method("GET")
            .uri(format!("/api/v1/orders/{}", accepted.order_id))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())?;
        let get_order_resp = app.clone().oneshot(get_order_req).await?;
        assert_eq!(get_order_resp.status(), StatusCode::OK);
        let ord: OrderDto = read_json(get_order_resp).await?;
        assert_eq!(ord.status, "filled");

        let pos_req = Request::builder()
            .method("GET")
            .uri("/api/v1/positions")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())?;
        let pos_resp = app.clone().oneshot(pos_req).await?;
        let positions: Vec<PositionDto> = read_json(pos_resp).await?;
        assert_eq!(positions.len(), 1);

        let close_req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/positions/{}/close", positions[0].id))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from("{}"))?;
        let close_resp = app.clone().oneshot(close_req).await?;
        assert_eq!(close_resp.status(), StatusCode::ACCEPTED);

        tokio::time::sleep(Duration::from_millis(120)).await;
        let pos_after_req = Request::builder()
            .method("GET")
            .uri("/api/v1/positions")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())?;
        let pos_after_resp = app.oneshot(pos_after_req).await?;
        let positions_after: Vec<PositionDto> = read_json(pos_after_resp).await?;
        assert!(positions_after.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn auth_rotation_logout_and_duplicate_order_prevention(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let app = test_app().await;

        let login_req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"email":"trader@demo.forexpro.local","password":"DemoTrader#2026","device_name":"auth-test","platform":"desktop"}"#,
            ))?;
        let login_resp = app.clone().oneshot(login_req).await?;
        assert_eq!(login_resp.status(), StatusCode::OK);
        let login_data: LoginResponse = read_json(login_resp).await?;
        let access1 = login_data.access_token.ok_or("missing access token")?;
        let refresh1 = login_data.refresh_token.ok_or("missing refresh token")?;

        // Rotate refresh token
        let refresh_req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/refresh")
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"refresh_token":"{refresh1}"}}"#)))?;
        let refresh_resp = app.clone().oneshot(refresh_req).await?;
        assert_eq!(refresh_resp.status(), StatusCode::OK);
        let rotated: forexpro_protocol::AuthTokensResponse = read_json(refresh_resp).await?;
        assert_ne!(rotated.refresh_token, refresh1);

        // Old refresh token replay must fail
        let replay_req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/refresh")
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"refresh_token":"{refresh1}"}}"#)))?;
        let replay_resp = app.clone().oneshot(replay_req).await?;
        assert_eq!(replay_resp.status(), StatusCode::UNAUTHORIZED);

        // Idempotent retry on POST /orders returns identical order_id and creates 1 order
        let idem_body = r#"{"symbol":"EURUSD","side":"buy","type":"market","volume":"0.10","max_slippage_points":10}"#;
        let ord1 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/orders")
                    .header("authorization", format!("Bearer {}", rotated.access_token))
                    .header("idempotency-key", "dup-check-1")
                    .header("content-type", "application/json")
                    .body(Body::from(idem_body))?,
            )
            .await?;
        let ord2 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/orders")
                    .header("authorization", format!("Bearer {}", rotated.access_token))
                    .header("idempotency-key", "dup-check-1")
                    .header("content-type", "application/json")
                    .body(Body::from(idem_body))?,
            )
            .await?;
        assert_eq!(ord1.status(), StatusCode::ACCEPTED);
        assert_eq!(ord2.status(), StatusCode::ACCEPTED);
        let a1: PlaceOrderAcceptedResponse = read_json(ord1).await?;
        let a2: PlaceOrderAcceptedResponse = read_json(ord2).await?;
        assert_eq!(a1.order_id, a2.order_id);

        // Logout revokes session so /me rejects subsequent calls
        let logout_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/logout")
                    .header("authorization", format!("Bearer {}", rotated.access_token))
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))?,
            )
            .await?;
        assert_eq!(logout_resp.status(), StatusCode::NO_CONTENT);

        let me_after = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/me")
                    .header("authorization", format!("Bearer {}", rotated.access_token))
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(me_after.status(), StatusCode::UNAUTHORIZED);
        let _ = access1;
        Ok(())
    }

    #[tokio::test]
    async fn openapi_contract_exposes_versioned_paths_and_decimal_strings(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let app = test_app().await;
        let resp = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/openapi.json")
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(resp.status(), StatusCode::OK);
        let spec: serde_json::Value = read_json(resp).await?;

        assert_eq!(spec["openapi"], "3.1.0");
        let paths = spec["paths"].as_object().ok_or("missing paths object")?;
        for required in [
            "/api/v1/health",
            "/api/v1/auth/login",
            "/api/v1/auth/refresh",
            "/api/v1/auth/logout",
            "/api/v1/me",
            "/api/v1/instruments",
            "/api/v1/quotes",
            "/api/v1/orders",
            "/api/v1/orders/{id}",
            "/api/v1/positions",
            "/api/v1/positions/{id}",
            "/api/v1/positions/{id}/close",
        ] {
            assert!(paths.contains_key(required), "missing path {required}");
        }

        // Verify financial fields are typed as strings and zero Tauri fields appear
        let text = serde_json::to_string(&spec)?;
        assert!(!text.to_lowercase().contains("tauri"));
        assert_eq!(
            spec["components"]["schemas"]["QuoteDto"]["properties"]["bid"]["type"],
            "string"
        );
        assert_eq!(
            spec["components"]["schemas"]["PlaceOrderRequest"]["properties"]["volume"]["type"],
            "string"
        );
        Ok(())
    }

    #[tokio::test]
    async fn websocket_streams_snapshot_filters_symbols_and_replays_on_reconnect(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let app = test_app().await;

        // Unauthenticated WS upgrade returns structured JSON error
        let unauth_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/ws")
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(unauth_resp.status(), StatusCode::UNAUTHORIZED);
        let err_json: forexpro_protocol::ApiErrorBody = read_json(unauth_resp).await?;
        assert_eq!(err_json.error.code, "UNAUTHORIZED");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app_srv = app.clone();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app_srv).await;
        });

        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"trader@demo.forexpro.local","password":"DemoTrader#2026","device_name":"ws-test","platform":"ios"}"#,
                    ))?,
            )
            .await?;
        let login_data: LoginResponse = read_json(login_resp).await?;
        let token = login_data.access_token.ok_or("missing token")?;

        let ws_url = format!("ws://{addr}/api/v1/ws?token={token}");
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await?;

        // First frame must be snapshot
        let first_msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await?
            .ok_or("ws closed")??;
        let snap: forexpro_protocol::WsEnvelope = serde_json::from_str(first_msg.to_text()?)?;
        assert_eq!(snap.msg_type, "snapshot");
        let mut last_seq = snap.seq;

        // Subscribe only to EURUSD at max 50ms rate
        ws.send(Message::Text(
            r#"{"op":"subscribe","symbols":["EURUSD"],"max_rate_ms":50}"#.to_string(),
        ))
        .await?;

        // Malformed client message returns structured error frame without disconnecting
        ws.send(Message::Text("{invalid_json".to_string())).await?;
        let mut saw_error_frame = false;
        let mut saw_eurusd_quote = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && !(saw_error_frame && saw_eurusd_quote) {
            if let Ok(Some(Ok(Message::Text(txt)))) =
                tokio::time::timeout(Duration::from_millis(250), ws.next()).await
            {
                let env: forexpro_protocol::WsEnvelope = serde_json::from_str(&txt)?;
                assert!(env.seq >= last_seq);
                last_seq = env.seq;
                if env.msg_type == "error" {
                    assert_eq!(env.data["error"]["code"], "INVALID_WS_MESSAGE");
                    saw_error_frame = true;
                } else if env.msg_type == "quote.updated" && saw_error_frame {
                    // Only assert filtering after the server processed subscribe (ordered before the error frame)
                    assert_eq!(env.data["symbol"], "EURUSD");
                    assert!(env.data["bid"].is_string());
                    saw_eurusd_quote = true;
                }
            }
        }
        assert!(saw_error_frame && saw_eurusd_quote);

        let _ = ws.close(None).await;

        // Place an order while disconnected, then reconnect with last_seq
        let ord_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/orders")
                    .header("authorization", format!("Bearer {token}"))
                    .header("idempotency-key", "ws-replay-1")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"symbol":"EURUSD","side":"buy","type":"market","volume":"0.10"}"#,
                    ))?,
            )
            .await?;
        assert_eq!(ord_resp.status(), StatusCode::ACCEPTED);
        tokio::time::sleep(Duration::from_millis(120)).await;

        let replay_url = format!("ws://{addr}/api/v1/ws?token={token}&last_seq={last_seq}");
        let (mut ws2, _) = tokio_tungstenite::connect_async(&replay_url).await?;

        let mut saw_replayed_order = false;
        let mut prev_seq = last_seq;
        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline2 {
            if let Ok(Some(Ok(Message::Text(txt)))) =
                tokio::time::timeout(Duration::from_millis(200), ws2.next()).await
            {
                let env: forexpro_protocol::WsEnvelope = serde_json::from_str(&txt)?;
                assert!(env.seq > prev_seq);
                prev_seq = env.seq;
                if env.msg_type == "order.updated" && env.data["status"] == "filled" {
                    saw_replayed_order = true;
                    break;
                }
            }
        }
        assert!(saw_replayed_order);

        srv_handle.abort();
        Ok(())
    }

    #[tokio::test]
    async fn register_and_google_config_work_for_new_demo_traders(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let app = test_app().await;

        let cfg_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/auth/config")
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(cfg_resp.status(), StatusCode::OK);
        let cfg_json: forexpro_protocol::AuthConfigResponse = read_json(cfg_resp).await?;
        assert!(cfg_json.registration_enabled);
        assert!(!cfg_json.google_enabled);

        // Register a new user and confirm they receive a $100,000 DEMO account
        let reg_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/register")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"newuser@demo.forexpro.local","password":"StrongPass#2026","device_name":"web","platform":"web"}"#,
                    ))?,
            )
            .await?;
        assert_eq!(reg_resp.status(), StatusCode::CREATED);
        let tokens: forexpro_protocol::AuthTokensResponse = read_json(reg_resp).await?;
        assert_eq!(tokens.environment, "DEMO");

        let acc_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/account")
                    .header("authorization", format!("Bearer {}", tokens.access_token))
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(acc_resp.status(), StatusCode::OK);
        let acc: forexpro_protocol::AccountSummaryDto = read_json(acc_resp).await?;
        assert_eq!(acc.balance.to_string(), "100000.00");

        // Duplicate registration returns 409 Conflict
        let dup_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/register")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"newuser@demo.forexpro.local","password":"StrongPass#2026","device_name":"web","platform":"web"}"#,
                    ))?,
            )
            .await?;
        assert_eq!(dup_resp.status(), StatusCode::CONFLICT);

        // Google auth returns 503 until GOOGLE_CLIENT_ID is configured
        let g_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/google")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"id_token":"dummy","device_name":"web","platform":"web"}"#,
                    ))?,
            )
            .await?;
        assert_eq!(g_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        Ok(())
    }

    #[tokio::test]
    async fn admin_risk_limits_positions_and_rbac_enforced(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let app = test_app().await;

        let trader_login = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"trader@demo.forexpro.local","password":"DemoTrader#2026","device_name":"cli","platform":"android"}"#,
                    ))?,
            )
            .await?;
        let trader_tokens: LoginResponse = read_json(trader_login).await?;
        let trader_tok = trader_tokens.access_token.ok_or("missing trader token")?;

        // Trader is forbidden from admin endpoints
        let forbidden = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/admin/positions")
                    .header("authorization", format!("Bearer {trader_tok}"))
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

        let admin_login = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"admin@demo.forexpro.local","password":"DemoAdmin#2026","device_name":"admin","platform":"web"}"#,
                    ))?,
            )
            .await?;
        let admin_tokens: LoginResponse = read_json(admin_login).await?;
        let admin_tok = admin_tokens.access_token.ok_or("missing admin token")?;

        // Update risk limits
        let upd_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/v1/admin/risk-limits")
                    .header("authorization", format!("Bearer {admin_tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"max_total_exposure_lots":"500.00","max_orders_per_minute":250}"#,
                    ))?,
            )
            .await?;
        assert_eq!(upd_resp.status(), StatusCode::OK);
        let ov: forexpro_protocol::AdminOverviewDto = read_json(upd_resp).await?;
        assert_eq!(ov.max_total_exposure_lots, "500.00");
        assert_eq!(ov.max_orders_per_minute, 250);

        // Allow quote pipeline to emit a fresh tick after CPU-bound Argon2 logins on single-thread test runtime
        tokio::time::sleep(Duration::from_millis(120)).await;

        // Place an order as trader -> verify admin sees open risk book & can force close
        let ord_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/orders")
                    .header("authorization", format!("Bearer {trader_tok}"))
                    .header("idempotency-key", "adm-pos-1")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"symbol":"EURUSD","side":"buy","type":"market","volume":"0.20"}"#,
                    ))?,
            )
            .await?;
        let ord_status = ord_resp.status();
        let ord_body =
            String::from_utf8_lossy(&axum::body::to_bytes(ord_resp.into_body(), 64 * 1024).await?)
                .to_string();
        assert_eq!(
            ord_status,
            StatusCode::ACCEPTED,
            "order rejected: {ord_body}"
        );
        tokio::time::sleep(Duration::from_millis(80)).await;

        let pos_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/admin/positions")
                    .header("authorization", format!("Bearer {admin_tok}"))
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(pos_resp.status(), StatusCode::OK);
        let positions: Vec<forexpro_protocol::AdminPositionDto> = read_json(pos_resp).await?;
        assert!(!positions.is_empty());

        let close_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/admin/positions/{}/close", positions[0].id))
                    .header("authorization", format!("Bearer {admin_tok}"))
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(close_resp.status(), StatusCode::ACCEPTED);
        Ok(())
    }
}
