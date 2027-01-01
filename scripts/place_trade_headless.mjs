// Zero-dependency Node.js >= 22 headless API + WebSocket trade verification script.
// Run: node scripts/place_trade_headless.mjs

const BASE = process.env.API_BASE ?? "http://127.0.0.1:8080/api/v1";

async function req(method, path, token, body, extraHeaders = {}) {
  const headers = { ...extraHeaders };
  if (token) headers["Authorization"] = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(`${BASE}${path}`, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  const data = text ? JSON.parse(text) : {};
  if (!res.ok) {
    throw new Error(`${method} ${path} failed (${res.status}): ${text}`);
  }
  return data;
}

async function main() {
  const login = await req("POST", "/auth/login", null, {
    email: "trader@demo.forexpro.local",
    password: "DemoTrader#2026",
    device_name: "Mobile API Check",
    platform: "android",
  });
  const token = login.access_token;
  console.log("Authenticated environment:", login.environment);

  const quotes = await req("GET", "/quotes", token);
  console.log("Quotes count:", quotes.length);

  const idem = crypto.randomUUID();
  const order1 = await req(
    "POST",
    "/orders",
    token,
    {
      symbol: "EURUSD",
      side: "buy",
      type: "market",
      volume: "0.10",
      max_slippage_points: 10,
      stop_loss: "1.07000",
      take_profit: "1.10000",
    },
    { "Idempotency-Key": idem }
  );
  const order2 = await req(
    "POST",
    "/orders",
    token,
    {
      symbol: "EURUSD",
      side: "buy",
      type: "market",
      volume: "0.10",
      max_slippage_points: 10,
    },
    { "Idempotency-Key": idem }
  );

  if (order1.order_id !== order2.order_id) {
    throw new Error("Idempotency failed!");
  }
  console.log("Idempotent order placed:", order1.order_id);

  await new Promise((r) => setTimeout(r, 250));
  const positions = await req("GET", "/positions", token);
  console.log("Open positions:", positions.length, "Unrealized P&L:", positions[0]?.unrealized_pnl);

  if (positions.length > 0) {
    await req("POST", `/positions/${positions[0].id}/close`, token, {});
    await new Promise((r) => setTimeout(r, 250));
  }

  const account = await req("GET", "/account", token);
  console.log("Final account balance:", account.balance, "Equity:", account.equity);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
