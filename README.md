# ForexPro Terminal — Rust + Tauri Trading Platform (DEMO)

> **Compliance Notice:** This platform runs exclusively in **DEMO** mode with a simulated Liquidity Provider (`SimulatorLp`) and virtual funds. No real-money trading, real client funds, or live LP credentials are enabled.

## Architecture

API-first multi-client platform designed for the Tauri desktop terminal, Web Admin Panel, and future mobile clients:

```text
apps/terminal/       Tauri 2.x desktop app (React, TypeScript, Vite, Zustand, TradingView Lightweight Charts)
apps/admin/          Web Admin & Risk Console (React, TypeScript, Vite)
crates/domain/       Exact rust_decimal financial math, domain types, order state machine
crates/protocol/     OpenAPI 3.1 DTOs, REST & WebSocket envelopes
crates/lp-core/      LiquidityProvider async trait & LP events
crates/lp-sim/       Simulator LP (EURUSD, GBPUSD, USDJPY, USDCHF, AUDUSD, XAUUSD)
crates/aggregator/   Quote aggregation, markup, stale/crossed/outlier filtering, M1-D1 candles
crates/risk/         Server-side pre-trade risk engine, kill switch, rate limit, margin health
crates/oms/          Order Management System, idempotency, Smart Order Router, ledger & positions
services/server/     Axum REST /api/v1 + WebSocket /api/v1/ws + Prometheus /metrics
migrations/          PostgreSQL 16 + TimescaleDB schema & append-only ledger trigger
docs/                openapi.json (OpenAPI 3.1) & websocket.md & design-notes.md
scripts/             Headless API trade verification scripts (no desktop required)
```

## Prerequisites

- **Rust stable** (`rustup`, `cargo`, `rustfmt`, `clippy`) + Windows MSVC Build Tools & WebView2
- **Node.js LTS** (`>= 20`) & **pnpm** (`>= 9`)
- **Docker** (optional for PostgreSQL + TimescaleDB, Prometheus, and Grafana)

## Quick Start

### 1. Start Infrastructure (Optional for PostgreSQL/TimescaleDB + Monitoring)

```powershell
docker compose up -d
```

By default (`STORAGE_MODE=memory`), the server runs cleanly with zero external database dependencies for fast local evaluation. Set `STORAGE_MODE=postgres` and `DATABASE_URL` in `.env` (see `.env.example`) to use TimescaleDB/PostgreSQL.

### 2. Run the Axum Backend API

```powershell
cargo run -p forexpro-server
```

Server listens on `http://127.0.0.1:8080`:
- OpenAPI 3.1 JSON: `GET /api/v1/openapi.json`
- WebSocket stream: `GET /api/v1/ws`
- Prometheus metrics: `GET /metrics`
- Health check: `GET /healthz`

Regenerate `docs/openapi.json` directly from Rust types:

```powershell
cargo run -p forexpro-server -- --dump-openapi > docs/openapi.json
```

### 3. Install Frontend Dependencies & Launch Desktop Terminal / Admin Console

```powershell
pnpm install
pnpm dev:tauri       # Launches Vite UI + Tauri 2.x desktop window
# Or run web-only previews:
pnpm dev:terminal    # http://localhost:5173
pnpm dev:admin       # http://localhost:5174
```

### 4. Seeded Demo Accounts

| Role | Email | Password | 2FA |
|---|---|---|---|
| Trader | `trader@demo.forexpro.local` | `DemoTrader#2026` | Off |
| Trader (2FA) | `trader2fa@demo.forexpro.local` | `DemoTrader#2026` | TOTP Secret `JBSWY3DPEHPK3PXP` |
| Admin / Risk | `admin@demo.forexpro.local` | `DemoAdmin#2026` | Off |

### 5. Prove Mobile-Readiness Without the Desktop App

With the server running:

```powershell
.\scripts\place_trade_headless.ps1
# or
node .\scripts\place_trade_headless.mjs
```

## Quality & Verification Checks

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --exclude forexpro-trading-terminal
pnpm typecheck
pnpm build
```
