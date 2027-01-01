import type { Candle } from "../types/api";

export interface LinePoint {
  time: number;
  value: number;
}

export function computeSMA(candles: Candle[], period: number): LinePoint[] {
  const out: LinePoint[] = [];
  if (candles.length < period) return out;
  for (let i = period - 1; i < candles.length; i++) {
    let sum = 0;
    for (let j = i - period + 1; j <= i; j++) {
      sum += Number(candles[j].close);
    }
    out.push({
      time: Math.floor(new Date(candles[i].open_time).getTime() / 1000),
      value: sum / period,
    });
  }
  return out;
}

export function computeEMA(candles: Candle[], period: number): LinePoint[] {
  const out: LinePoint[] = [];
  if (candles.length < period) return out;
  const k = 2 / (period + 1);
  let ema =
    candles
      .slice(0, period)
      .reduce((acc, c) => acc + Number(c.close), 0) / period;
  out.push({
    time: Math.floor(new Date(candles[period - 1].open_time).getTime() / 1000),
    value: ema,
  });
  for (let i = period; i < candles.length; i++) {
    ema = Number(candles[i].close) * k + ema * (1 - k);
    out.push({
      time: Math.floor(new Date(candles[i].open_time).getTime() / 1000),
      value: ema,
    });
  }
  return out;
}

export function computeRSI(candles: Candle[], period = 14): LinePoint[] {
  const out: LinePoint[] = [];
  if (candles.length <= period) return out;
  let gains = 0;
  let losses = 0;
  for (let i = 1; i <= period; i++) {
    const diff = Number(candles[i].close) - Number(candles[i - 1].close);
    if (diff >= 0) gains += diff;
    else losses -= diff;
  }
  let avgGain = gains / period;
  let avgLoss = losses / period;
  for (let i = period + 1; i < candles.length; i++) {
    const diff = Number(candles[i].close) - Number(candles[i - 1].close);
    const g = diff > 0 ? diff : 0;
    const l = diff < 0 ? -diff : 0;
    avgGain = (avgGain * (period - 1) + g) / period;
    avgLoss = (avgLoss * (period - 1) + l) / period;
    const rs = avgLoss === 0 ? 100 : avgGain / avgLoss;
    const rsi = 100 - 100 / (1 + rs);
    out.push({
      time: Math.floor(new Date(candles[i].open_time).getTime() / 1000),
      value: rsi,
    });
  }
  return out;
}

export function computeMACD(
  candles: Candle[]
): { macd: LinePoint[]; signal: LinePoint[] } {
  const ema12 = computeEMA(candles, 12);
  const ema26 = computeEMA(candles, 26);
  const map12 = new Map(ema12.map((p) => [p.time, p.value]));
  const macd: LinePoint[] = [];
  for (const p26 of ema26) {
    const v12 = map12.get(p26.time);
    if (v12 !== undefined) {
      macd.push({ time: p26.time, value: v12 - p26.value });
    }
  }
  const signal: LinePoint[] = [];
  if (macd.length >= 9) {
    const k = 2 / 10;
    let sig = macd.slice(0, 9).reduce((a, b) => a + b.value, 0) / 9;
    signal.push({ time: macd[8].time, value: sig });
    for (let i = 9; i < macd.length; i++) {
      sig = macd[i].value * k + sig * (1 - k);
      signal.push({ time: macd[i].time, value: sig });
    }
  }
  return { macd, signal };
}
