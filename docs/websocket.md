# ForexPro WebSocket Protocol (`/api/v1/ws`)

## Connection & Authentication

Connect over TLS (`wss://` in deployed environments, `ws://127.0.0.1:8080/api/v1/ws` in local demo):

- Header: `Authorization: Bearer <access_token>`
- Or query parameter (for browser/mobile WebSocket clients): `/api/v1/ws?token=<access_token>&last_seq=48213`

Unauthenticated or expired upgrade requests fail with `401 Unauthorized` and a standard JSON `ApiErrorBody`:

```json
{
  "error": {
    "code": "INVALID_TOKEN",
    "message": "Invalid or expired WebSocket token",
    "request_id": "req_77"
  }
}
```

## Mandatory Compatibility Rules

1. All prices, volumes, balances, margin, and P&L values are encoded as decimal strings (never JSON floats).
2. All timestamps are UTC ISO 8601 (`YYYY-MM-DDTHH:MM:SS.sssZ`).
3. IDs are opaque strings (`ord_...`, `pos_...`, `acc_...`).
4. Clients MUST ignore unknown fields within `/api/v1`.
5. Zero Tauri-specific or desktop-specific fields exist in any frame; desktop, web admin, and mobile clients consume the exact same stream.

## Client -> Server Messages

### Subscribe / Throttle / Replay

```json
{
  "op": "subscribe",
  "symbols": ["EURUSD", "GBPUSD", "USDJPY"],
  "max_rate_ms": 100,
  "last_seq": 48213
}
```

- `symbols`: Empty array subscribes to all symbols; non-empty array filters `quote.updated` frames to only the requested symbols (saves mobile bandwidth and battery).
- `max_rate_ms`: Minimum interval in milliseconds (`25` to `5000`) between `quote.updated` frames per symbol.
- `last_seq`: Optional sequence number last processed by the client.

### Heartbeat Ping

```json
{
  "op": "ping",
  "ts": "2026-12-15T09:30:00.000Z"
}
```

## Reconnect, Replay & Snapshot Semantics

1. On initial connect without `last_seq`, the server emits a `snapshot` envelope containing `quotes`, `orders`, `positions`, and `account` with the current watermark `seq`.
2. On reconnect with `last_seq` (via query `?last_seq=...` or `subscribe.last_seq`):
   - If `last_seq` is within the server's in-memory replay window (last 2,000 events), all missed events with `seq > last_seq` scoped to the authenticated account are replayed in strictly increasing `seq` order.
   - If the gap exceeds the replay window (or the server restarted), the server emits a fresh `snapshot` envelope so the client resynchronizes cleanly.
3. If the client's receiver lags behind the broadcast channel, the server automatically sends a fresh `snapshot`.

## Server -> Client Envelope

Every server frame uses a uniform envelope:

```json
{
  "type": "order.updated",
  "seq": 48213,
  "ts": "2026-12-15T09:30:00.123Z",
  "data": {}
}
```

### Event Types

| `type` | Description | `data` payload |
|---|---|---|
| `snapshot` | Initial or post-gap full state | `{ "quotes": [...], "orders": [...], "positions": [...], "account": {...} }` |
| `quote.updated` | Aggregated top-of-book quote | `QuoteDto` (`symbol`, `bid`, `ask`, `spread_points`, `high_24h`, `low_24h`, `stale`, `ts`) |
| `order.updated` | Order state transition / fill | `OrderDto` (`id`, `status`, `filled_volume`, `avg_fill_price`, ...) |
| `position.updated` | Position open, SL/TP modify, or close | `PositionDto` (`id`, `symbol`, `side`, `volume`, `unrealized_pnl`, ...) |
| `account.updated` | Balance, equity, margin update | `AccountSummaryDto` |
| `pong` | Heartbeat response | `{ "ts": "..." }` |
| `error` | Malformed client WS frame error | `ApiErrorBody` (`{ "error": { "code", "message", "request_id" } }`) |
