# ForexPro Public API Reference (`/api/v1`)

Machine-readable OpenAPI 3.1 specification: [openapi.json](./openapi.json) (also served live at `GET /api/v1/openapi.json`).

## Compatibility & Wire Format Rules

- **Versioned paths:** All public endpoints live under `/api/v1`. Within `v1`, only additive optional fields may be introduced; breaking changes require `/api/v2`.
- **Financial representation:** All prices, volumes, balances, margin, commissions, and P&L values are serialized as **decimal strings** (never floats).
- **Timestamps:** All timestamps use UTC ISO 8601 (`YYYY-MM-DDTHH:MM:SS.sssZ`).
- **Opaque IDs:** All entity IDs (`order_id`, `position_id`, `account_id`, etc.) are opaque strings.
- **Client-agnostic:** Zero Tauri or desktop-specific fields exist; mobile, web, and desktop clients use identical endpoints.
- **Standard Error Envelope:**
  ```json
  {
    "error": {
      "code": "INSUFFICIENT_MARGIN",
      "message": "Not enough free margin",
      "request_id": "req_77"
    }
  }
  ```

## Implemented Endpoints

### System & Operations
| Method & Path | Auth | Purpose |
|---|---|---|
| `GET /healthz` | Public | Liveness probe (`status`, `environment`, `ts`) |
| `GET /readyz` | Public | Readiness probe (DB `SELECT 1` + LP connectivity) |
| `GET /metrics` | Public | Prometheus exposition metrics |
| `GET /api/v1/health` | Public | Versioned readiness status (`HealthStatusDto`) |
| `GET /api/v1/openapi.json` | Public | Live OpenAPI 3.1 JSON document |

### Authentication & Sessions
| Method & Path | Auth | Purpose |
|---|---|---|
| `POST /api/v1/auth/login` | Public | Argon2 password login; returns JWT + rotating refresh token or 2FA challenge |
| `POST /api/v1/auth/2fa` | Challenge Token | Verifies 6-digit TOTP code and issues tokens |
| `POST /api/v1/auth/refresh` | Refresh Token | Rotates refresh token and issues a new short-lived access token |
| `POST /api/v1/auth/logout` | Bearer | Revokes current device session immediately |
| `GET /api/v1/me` | Bearer | Authenticated user profile & active account ID |
| `GET /api/v1/sessions` | Bearer | Lists active device sessions |
| `DELETE /api/v1/sessions/{id}` | Bearer | Remote logout for a specific device session |
| `POST /api/v1/devices/push-token` | Bearer | Registers mobile push notification token for a device session |

### Market Data
| Method & Path | Auth | Purpose |
|---|---|---|
| `GET /api/v1/instruments` | Bearer | Lists tradable symbols, precision, lot limits, and swaps |
| `GET /api/v1/quotes` | Bearer | Latest aggregated bid/ask, spread points, 24h high/low, and stale flag |
| `GET /api/v1/candles?symbol=&timeframe=&limit=` | Bearer | Historical OHLCV candles (`M1`, `M5`, `M15`, `H1`, `H4`, `D1`) |

### Orders & Positions
| Method & Path | Auth | Purpose |
|---|---|---|
| `POST /api/v1/orders/preview` | Bearer | Server-side margin, commission, and pre-trade risk preview |
| `POST /api/v1/orders` | Bearer + `Idempotency-Key` | Places Market, Limit, Stop, or Stop-Limit order (`202 Accepted`) |
| `GET /api/v1/orders` | Bearer | Lists orders for active account |
| `GET /api/v1/orders/{id}` | Bearer | Fetches single order state and fill details |
| `PATCH /api/v1/orders/{id}` | Bearer | Modifies limit/stop price or SL/TP on non-terminal order |
| `DELETE /api/v1/orders/{id}` | Bearer | Cancels non-terminal order |
| `GET /api/v1/positions` | Bearer | Lists open positions with live unrealized P&L |
| `PATCH /api/v1/positions/{id}` | Bearer | Modifies position SL/TP |
| `POST /api/v1/positions/{id}/close` | Bearer | Full or partial position close (`202 Accepted`) |

### Account, History & Statements
| Method & Path | Auth | Purpose |
|---|---|---|
| `GET /api/v1/account` | Bearer | Balance, equity, margin used, free margin, margin level % |
| `GET /api/v1/history` | Bearer | Trade execution history |
| `GET /api/v1/statements` | Bearer | Account statement (summary, closed positions, executions) |

### Admin & Risk Operations
| Method & Path | Auth | Purpose |
|---|---|---|
| `GET /api/v1/admin/overview` | Bearer (Admin/Risk) | Kill switch status, risk config, LP health, and live exposure |
| `POST /api/v1/admin/kill-switch` | Bearer (Admin/Risk) | Enables/disables global trading kill switch with audit reason |
| `PATCH /api/v1/admin/instruments/{symbol}` | Bearer (Admin/Risk) | Updates symbol enabled state, markup points, and max lot |
| `GET /api/v1/admin/audit-log` | Bearer (Admin/Risk) | Lists administrative and system audit log entries |

### Real-Time Stream
| Method & Path | Auth | Purpose |
|---|---|---|
| `GET /api/v1/ws` | Bearer / `?token=` | WebSocket stream for `snapshot`, `quote.updated`, `order.updated`, `position.updated`, `account.updated`, `pong`, and `error` |
