# Design Notes & Open Questions

## 1. Architecture & Mobile-Readiness

- **Strict Server-Side Authority:** All order validation, margin checks, P&L calculation, risk limits, kill switch enforcement, and LP communication reside inside `crates/domain`, `crates/risk`, `crates/aggregator`, `crates/oms`, and `services/server`.
- **Thin Desktop Shell (`apps/terminal/src-tauri`):** Holds zero business logic, zero database drivers, and zero LP secrets. It acts strictly as an authenticated REST forwarder and WebSocket-to-Tauri-Channel batching bridge (~50 ms batching).
- **Wire Compatibility:** All monetary/price/volume quantities serialize as decimal strings (`rust_decimal::serde::str`), timestamps are UTC ISO 8601, and WebSocket streams support `symbols` filtering, `max_rate_ms` throttling, and `last_seq` replay/snapshot fallback for mobile battery and flaky cellular links.

## 2. FIX 4.4 Engine Evaluation (Milestone M4 Preparation)

Per Section 4 of the specification (*"Evaluate a mature engine (e.g. QuickFIX gateway) against Rust crates"*):

| Criterion | QuickFIX Sidecar / Gateway (C++ / JNI / Python / Go) | Native Rust FIX Crates (e.g., `fefix` / `hotfix`) |
|---|---|---|
| Protocol maturity & recovery | Battle-tested FIX 4.4 gap-fill, `ResendRequest (2)`, sequence persistence, repeating groups | Smaller ecosystem; custom edge-case handling often required per LP dialect |
| Integration with Tokio/Axum | Requires IPC boundary (gRPC / Unix socket / Redis Streams) between `lp-fix-gateway` adapter and QuickFIX process | In-process async Tokio task implementing `LiquidityProvider` directly |
| Operational risk | Separate process lifecycle to monitor, but isolates C++ memory & cert quirks from OMS | Single binary deployment; zero FFI/sidecar overhead |

**Recommendation for M4:** Implement `crates/lp-fix` behind the existing `LiquidityProvider` trait. Use a dedicated **QuickFIX gateway sidecar** communicating over local gRPC/TCP with `crates/lp-fix` when integrating with LPs that have complex custom FIX 4.4 repeating groups or strict FIX certification suites, while keeping sequence logs and raw FIX messages persisted in `fix_messages` (PostgreSQL).

## 3. Compliance Gate (RBI ETP Directions, 2025)

- System boots exclusively in `TRADING_ENV=DEMO` with synthetic demo funds (`acc_demo_1`, `$100,000.00` virtual USD) and `SimulatorLp`.
- Real-money trading, live LP credentials, and client deposits remain disabled until legal/compliance sign-off, KYC/AML integration, and RBI authorization are completed.

## 4. Open Questions for Stakeholders

1. Which specific first Liquidity Provider (LP) FIX 4.4 specification and demo credentials will be provisioned for Milestone M4?
2. Should cross-currency pairs (e.g., `EURGBP`, `EURJPY`) use dynamic triangle conversion against USD quotes or fixed end-of-day conversion rates for margin/P&L?
3. What TOTP issuer name and hardware-key/recovery-code policy is required for production 2FA rollout?
4. For the 5-day demo soak test, should tick ingestion into TimescaleDB `ticks` be batched asynchronously (e.g., every 250 ms via `COPY` / batch `INSERT`) to sustain >1,000 ticks/sec?
