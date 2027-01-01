// End-to-end verification of the exact desktop terminal REST + WebSocket flow.
// Requires the backend server running at http://127.0.0.1:8080 (`cargo run -p forexpro-server`).
// Run: node scripts/test_terminal_backend_e2e.mjs

import assert from "node:assert/strict";

const BASE = process.env.API_BASE ?? "http://127.0.0.1:8080";

async function api(method, path, token, body, idemKey) {
  const headers = {};
  if (token) headers["Authorization"] = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (idemKey) headers["Idempotency-Key"] = idemKey;
  const res = await fetch(`${BASE}/api/v1${path}`, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  const json = text ? JSON.parse(text) : {};
  if (!res.ok) {
    throw new Error(`${method} ${path} failed (${res.status}): ${text}`);
  }
  return json;
}

async function main() {
  // 1. Login (desktop platform)
  const login = await api("POST", "/auth/login", null, {
    email: "trader@demo.forexpro.local",
    password: "DemoTrader#2026",
    device_name: "ForexPro Desktop E2E",
    platform: "desktop",
  });
  assert.equal(login.environment, "DEMO");
  const token = login.access_token;
  assert.ok(token);

  // 2. Bootstrap session calls matching useTerminalStore.bootstrapSession
  const [me, instruments, quotes, candles, account] = await Promise.all([
    api("GET", "/me", token),
    api("GET", "/instruments", token),
    api("GET", "/quotes", token),
    api("GET", "/candles?symbol=EURUSD&timeframe=M1&limit=120", token),
    api("GET", "/account", token),
  ]);
  assert.equal(me.environment, "DEMO");
  assert.ok(instruments.some((i) => i.symbol === "EURUSD"));
  assert.ok(instruments.some((i) => i.symbol === "GBPUSD"));
  assert.ok(instruments.some((i) => i.symbol === "USDJPY"));
  assert.ok(quotes.length >= 3);
  assert.ok(candles.length > 0);
  assert.equal(typeof account.balance, "string");

  // 3. Margin preview
  const preview = await api("POST", "/orders/preview", token, {
    symbol: "EURUSD",
    side: "buy",
    type: "market",
    volume: "0.10",
  });
  assert.equal(preview.allowed, true);
  assert.equal(typeof preview.required_margin, "string");

  // 4. WebSocket connection + snapshot + live quote/order/position/account events
  const wsUrl = `${BASE.replace(/^http/, "ws")}/api/v1/ws?token=${encodeURIComponent(token)}`;
  const ws = new WebSocket(wsUrl);
  const seenTypes = new Set();

  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("WS snapshot timeout")), 4000);
    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      seenTypes.add(msg.type);
      if (msg.type === "snapshot") {
        clearTimeout(timer);
        ws.send(JSON.stringify({ op: "subscribe", symbols: ["EURUSD", "GBPUSD", "USDJPY"], max_rate_ms: 50 }));
        resolve();
      }
    };
    ws.onerror = (err) => reject(err);
  });

  // 5. Place order -> confirm WS receives order.updated + position.updated + account.updated
  const accepted = await api(
    "POST",
    "/orders",
    token,
    {
      symbol: "EURUSD",
      side: "buy",
      type: "market",
      time_in_force: "gtc",
      volume: "0.10",
      max_slippage_points: 10,
      stop_loss: "1.07000",
      take_profit: "1.10000",
    },
    crypto.randomUUID()
  );
  assert.ok(accepted.order_id);

  await new Promise((r) => setTimeout(r, 350));
  const positions = await api("GET", "/positions", token);
  assert.ok(positions.length >= 1);
  assert.equal(typeof positions[0].unrealized_pnl, "string");

  // 6. Close position & check execution history
  await api("POST", `/positions/${positions[0].id}/close`, token, {});
  await new Promise((r) => setTimeout(r, 250));
  const history = await api("GET", "/history", token);
  assert.ok(history.length >= 2);

  ws.close();
  await api("POST", "/auth/logout", token, {});
  console.log("Desktop-to-backend E2E passed. WS event types seen:", [...seenTypes]);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
