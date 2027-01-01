import { useEffect, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import {
  ColorType,
  createChart,
  type CandlestickData,
  type IChartApi,
  type ISeriesApi,
  type Time,
} from "lightweight-charts";
import { useTerminalStore } from "../store/useTerminalStore";
import type { Timeframe } from "../types/api";
import {
  computeEMA,
  computeMACD,
  computeRSI,
  computeSMA,
} from "../utils/indicators";

const TIMEFRAMES: Timeframe[] = ["M1", "M5", "M15", "H1", "H4", "D1"];

export function TradingChart() {
  const {
    selectedSymbol,
    selectedTimeframe,
    setSelectedTimeframe,
    candles,
    candlesLoading,
    candlesError,
    fetchCandles,
    activeQuote,
    activeInstrument,
  } = useTerminalStore(
    useShallow((s) => ({
      selectedSymbol: s.selectedSymbol,
      selectedTimeframe: s.selectedTimeframe,
      setSelectedTimeframe: s.setSelectedTimeframe,
      candles: s.candles,
      candlesLoading: s.candlesLoading,
      candlesError: s.candlesError,
      fetchCandles: s.fetchCandles,
      activeQuote: s.quotes[s.selectedSymbol],
      activeInstrument: s.instruments[s.selectedSymbol],
    }))
  );

  const [showMA, setShowMA] = useState(true);
  const [showEMA, setShowEMA] = useState(false);
  const [showRSI, setShowRSI] = useState(false);
  const [showMACD, setShowMACD] = useState(false);

  const containerRef = useRef<HTMLDivElement | null>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const candleSeriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const maSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const emaSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const rsiSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const macdSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const macdSignalRef = useRef<ISeriesApi<"Line"> | null>(null);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const chart = createChart(el, {
      layout: {
        background: { type: ColorType.Solid, color: "#0b111a" },
        textColor: "#9fb0c7",
      },
      grid: {
        vertLines: { color: "#172233" },
        horzLines: { color: "#172233" },
      },
      rightPriceScale: { borderColor: "#23324a" },
      timeScale: { borderColor: "#23324a", timeVisible: true },
      width: el.clientWidth,
      height: el.clientHeight || 380,
    });

    const candleSeries = chart.addCandlestickSeries({
      upColor: "#16c784",
      downColor: "#ea3943",
      borderVisible: false,
      wickUpColor: "#16c784",
      wickDownColor: "#ea3943",
    });
    const maSeries = chart.addLineSeries({ color: "#f5b83d", lineWidth: 2 });
    const emaSeries = chart.addLineSeries({ color: "#38bdf8", lineWidth: 2 });
    const rsiSeries = chart.addLineSeries({
      color: "#c084fc",
      lineWidth: 1,
      priceScaleId: "rsi",
    });
    const macdSeries = chart.addLineSeries({
      color: "#22d3ee",
      lineWidth: 1,
      priceScaleId: "macd",
    });
    const macdSignal = chart.addLineSeries({
      color: "#fb7185",
      lineWidth: 1,
      priceScaleId: "macd",
    });

    chartRef.current = chart;
    candleSeriesRef.current = candleSeries;
    maSeriesRef.current = maSeries;
    emaSeriesRef.current = emaSeries;
    rsiSeriesRef.current = rsiSeries;
    macdSeriesRef.current = macdSeries;
    macdSignalRef.current = macdSignal;

    const observer = new ResizeObserver(() => {
      if (containerRef.current && chartRef.current) {
        chartRef.current.applyOptions({
          width: containerRef.current.clientWidth,
          height: containerRef.current.clientHeight || 380,
        });
      }
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      chart.remove();
      chartRef.current = null;
    };
  }, []);

  useEffect(() => {
    const cs = candleSeriesRef.current;
    if (!cs) return;
    const digits = activeInstrument?.digits ?? 5;
    cs.applyOptions({
      priceFormat: {
        type: "price",
        precision: digits,
        minMove: Math.pow(10, -digits),
      },
    });

    const formatted: CandlestickData[] = candles.map((c) => ({
      time: Math.floor(new Date(c.open_time).getTime() / 1000) as Time,
      open: Number(c.open),
      high: Number(c.high),
      low: Number(c.low),
      close: Number(c.close),
    }));

    cs.setData(formatted);

    maSeriesRef.current?.setData(
      showMA
        ? computeSMA(candles, 20).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : []
    );
    emaSeriesRef.current?.setData(
      showEMA
        ? computeEMA(candles, 12).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : []
    );
    rsiSeriesRef.current?.setData(
      showRSI
        ? computeRSI(candles, 14).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : []
    );
    if (showMACD) {
      const m = computeMACD(candles);
      macdSeriesRef.current?.setData(
        m.macd.map((p) => ({ time: p.time as Time, value: p.value }))
      );
      macdSignalRef.current?.setData(
        m.signal.map((p) => ({ time: p.time as Time, value: p.value }))
      );
    } else {
      macdSeriesRef.current?.setData([]);
      macdSignalRef.current?.setData([]);
    }
  }, [candles, selectedSymbol, activeInstrument, showMA, showEMA, showRSI, showMACD]);

  // Live update last candle bar on incoming quote
  useEffect(() => {
    if (!activeQuote || candles.length === 0 || !candleSeriesRef.current) return;
    const last = candles[candles.length - 1];
    if (last.symbol !== activeQuote.symbol) return;
    const mid = (Number(activeQuote.bid) + Number(activeQuote.ask)) / 2;
    if (!Number.isFinite(mid)) return;
    candleSeriesRef.current.update({
      time: Math.floor(new Date(last.open_time).getTime() / 1000) as Time,
      open: Number(last.open),
      high: Math.max(Number(last.high), mid),
      low: Math.min(Number(last.low), mid),
      close: mid,
    });
  }, [activeQuote, candles]);

  return (
    <section className="panel chart-panel">
      <div className="panel-header">
        <div className="row-gap">
          <h2>{selectedSymbol}</h2>
          {activeQuote && (
            <span className="muted">
              Bid {activeQuote.bid} / Ask {activeQuote.ask}
            </span>
          )}
        </div>
        <div className="row-gap wrap">
          {TIMEFRAMES.map((tf) => (
            <button
              key={tf}
              type="button"
              className={`chip ${selectedTimeframe === tf ? "active" : ""}`}
              onClick={() => setSelectedTimeframe(tf)}
            >
              {tf}
            </button>
          ))}
          <span className="divider" />
          <button
            type="button"
            className={`chip ${showMA ? "active" : ""}`}
            onClick={() => setShowMA((v) => !v)}
          >
            MA20
          </button>
          <button
            type="button"
            className={`chip ${showEMA ? "active" : ""}`}
            onClick={() => setShowEMA((v) => !v)}
          >
            EMA12
          </button>
          <button
            type="button"
            className={`chip ${showRSI ? "active" : ""}`}
            onClick={() => setShowRSI((v) => !v)}
          >
            RSI14
          </button>
          <button
            type="button"
            className={`chip ${showMACD ? "active" : ""}`}
            onClick={() => setShowMACD((v) => !v)}
          >
            MACD
          </button>
        </div>
      </div>
      {candlesError && (
        <div className="row-between error-box" style={{ marginBottom: 6 }}>
          <span>{candlesError}</span>
          <button
            type="button"
            className="chip"
            onClick={() => void fetchCandles()}
          >
            Retry
          </button>
        </div>
      )}
      {candlesLoading && (
        <div className="muted" style={{ fontSize: 11, marginBottom: 4 }}>
          Loading {selectedSymbol} ({selectedTimeframe}) candles...
        </div>
      )}
      <div ref={containerRef} className="chart-canvas" />
    </section>
  );
}
