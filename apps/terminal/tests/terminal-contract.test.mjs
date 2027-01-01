import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  computeEMA,
  computeMACD,
  computeRSI,
  computeSMA,
} from "../src/utils/indicators.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const srcRoot = path.resolve(__dirname, "../src");

function makeCandles(count) {
  const base = Date.UTC(2026, 11, 17, 10, 0, 0);
  return Array.from({ length: count }, (_, i) => ({
    symbol: "EURUSD",
    timeframe: "M1",
    open_time: new Date(base + i * 60_000).toISOString(),
    open: (1.084 + i * 0.0001).toFixed(5),
    high: (1.0843 + i * 0.0001).toFixed(5),
    low: (1.0838 + i * 0.0001).toFixed(5),
    close: (1.0841 + i * 0.0001 + (i % 3 === 0 ? 0.0002 : -0.0001)).toFixed(5),
    volume: 100 + i,
  }));
}

test("chart indicators compute SMA, EMA, RSI, and MACD cleanly", () => {
  const candles = makeCandles(60);
  const sma20 = computeSMA(candles, 20);
  const ema12 = computeEMA(candles, 12);
  const rsi14 = computeRSI(candles, 14);
  const macd = computeMACD(candles);

  assert.equal(sma20.length, 41);
  assert.equal(ema12.length, 49);
  assert.ok(rsi14.length > 0);
  for (const pt of rsi14) {
    assert.ok(pt.value >= 0 && pt.value <= 100);
  }
  assert.ok(macd.macd.length > 0);
  assert.ok(macd.signal.length > 0);
});

test("terminal UI source contains no independent margin/P&L financial calculations or DB access", () => {
  const storeText = fs.readFileSync(
    path.join(srcRoot, "store/useTerminalStore.ts"),
    "utf8"
  );
  assert.equal(storeText.includes("quoteToUsd"), false);
  assert.equal(storeText.includes("contract_size"), false);
  assert.equal(storeText.includes("postgres://"), false);
});
