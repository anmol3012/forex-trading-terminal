# Reliability Audit Report

**Audit Date:** 2026-12-17

## 1. Static & Automated Reliability Audit

| Area | Mechanism Inspected | Finding / Action Taken | Runtime Verification Status |
|---|---|---|---|
| Order Idempotency & Duplicate Prevention | `OrderManagementSystem::submit_order` checks `(account_id, idempotency_key)` before risk/routing; SQL schema enforces `UNIQUE (account_id, idempotency_key)` | Verified in source & tested in `idempotent_order_submit_never_creates_duplicate_trade` and `auth_rotation_logout_and_duplicate_order_prevention` | Pending `cargo test` |
| Partial Fills -> Position Aggregation | **Bug Found & Fixed:** `open_or_augment_position` previously created a new `Position` per partial fill. Added `order_positions` map in `crates/oms/src/lib.rs` so partial fills on the same `OrderId` aggregate into one `Position` with weighted average `open_price` | Fixed in [crates/oms/src/lib.rs](file:///c:/PROJECTS/ForexPro%20Terminal/crates/oms/src/lib.rs); tested in `unresolved_timeout_stays_unknown_until_status_query_resolves_and_partial_fills_work` | Pending `cargo test` |
| Execution Timeout & Unknown Recovery | Orders experiencing LP timeout transition `Sent -> Unknown` and query `order_status` asynchronously without resending blindly | Tested in `timeout_queries_status_instead_of_resending_blindly` and `unresolved_timeout_stays_unknown_until_status_query_resolves_and_partial_fills_work` | Pending `cargo test` |
| LP Rejection & Failover | `SmartOrderRouter::select_lp` excludes rejected LPs and only fails over after confirmed `OrderRejected` | Verified in [crates/oms/src/router.rs](file:///c:/PROJECTS/ForexPro%20Terminal/crates/oms/src/router.rs) and `simulator_supports_partial_fill_and_reject` | Pending `cargo test` |
| WebSocket Disconnect & Replay | `last_seq` replays missed events from 2,000-entry ring buffer or emits fresh `snapshot` if gap > buffer; `RecvError::Lagged` triggers `snapshot` | Tested in `websocket_streams_snapshot_filters_symbols_and_replays_on_reconnect` | Pending `cargo test` |
| Database Persistence Error Visibility | **Issue Found & Fixed:** `services/server/src/state.rs` previously discarded `db.upsert_*` / `insert_*` errors with `let _ = ...`. Updated to log `tracing::error!` with entity IDs | Fixed in [services/server/src/state.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/state.rs) | Pending live Postgres test |
| Server Restart State Hydration | `STORAGE_MODE=postgres` runs migrations and persists writes, but does **not** yet reload open orders/positions/accounts from PostgreSQL into OMS memory on restart | Documented as remaining M3 technical debt | Not implemented |
| Database Reconnection / Outage | `sqlx::PgPool` manages pooled reconnects; `/readyz` & `/api/v1/health` execute `SELECT 1` and return `503` on failure | Code inspected in [services/server/src/db.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/db.rs) & [routes.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/routes.rs) | Pending Docker Postgres test |

## 2. Outstanding Reliability Tests Required on Rust + Docker Host

1. `cargo test --workspace --exclude forexpro-trading-terminal`
2. Start PostgreSQL (`docker compose up -d postgres`), boot server with `STORAGE_MODE=postgres`, place/close orders, restart Postgres, and confirm `/readyz` recovers from `503` to `200`.
3. Complete M3 cold-start SQLx hydration in `OrderManagementSystem` before claiming restart-safe persistence in production.
