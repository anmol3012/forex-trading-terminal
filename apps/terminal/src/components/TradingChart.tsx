import { useEffect, useMemo, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import {
  ColorType,
  createChart,
  LineStyle,
  type CandlestickData,
  type IChartApi,
  type IPriceLine,
  type ISeriesApi,
  type SingleValueData,
  type Time,
} from "lightweight-charts";
import { useTerminalStore } from "../store/useTerminalStore";
import type { Side, Timeframe } from "../types/api";
import {
  computeEMA,
  computeMACD,
  computeRSI,
  computeSMA,
} from "../utils/indicators";
import { PipPrice } from "./PipPrice";

const TIMEFRAMES: Timeframe[] = ["M1", "M5", "M15", "H1", "H4", "D1"];
type ChartStyle = "candles" | "hollow" | "area" | "line";

interface OhlcLegend {
  open: string;
  high: string;
  low: string;
  close: string;
  pct: string;
  up: boolean;
}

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
    positions,
    placeOrder,
    pushAlert,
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
      positions: s.positions,
      placeOrder: s.placeOrder,
      pushAlert: s.pushAlert,
    }))
  );

  const [chartStyle, setChartStyle] = useState<ChartStyle>("candles");
  const [showMA, setShowMA] = useState(true);
  const [showEMA, setShowEMA] = useState(false);
  const [showRSI, setShowRSI] = useState(false);
  const [showMACD, setShowMACD] = useState(false);
  const [quickLots, setQuickLots] = useState("0.10");
  const [quickSending, setQuickSending] = useState(false);
  const [hoverOhlc, setHoverOhlc] = useState<OhlcLegend | null>(null);
  const [utcNow, setUtcNow] = useState(() =>
    new Date().toISOString().slice(11, 19)
  );

  const containerRef = useRef<HTMLDivElement | null>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const candleSeriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const areaSeriesRef = useRef<ISeriesApi<"Area"> | null>(null);
  const lineSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const maSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const emaSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const rsiSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const macdSeriesRef = useRef<ISeriesApi<"Line"> | null>(null);
  const macdSignalRef = useRef<ISeriesApi<"Line"> | null>(null);
  const priceLinesRef = useRef<IPriceLine[]>([]);
  const digitsRef = useRef(5);
  digitsRef.current = activeInstrument?.digits ?? 5;

  useEffect(() => {
    const id = window.setInterval(() => {
      setUtcNow(new Date().toISOString().slice(11, 19));
    }, 1000);
    return () => window.clearInterval(id);
  }, []);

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
      crosshair: {
        mode: 0,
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
    const areaSeries = chart.addAreaSeries({
      lineColor: "#38bdf8",
      topColor: "rgba(56, 189, 248, 0.28)",
      bottomColor: "rgba(56, 189, 248, 0.02)",
      lineWidth: 2,
      visible: false,
    });
    const lineSeries = chart.addLineSeries({
      color: "#38bdf8",
      lineWidth: 2,
      visible: false,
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
    areaSeriesRef.current = areaSeries;
    lineSeriesRef.current = lineSeries;
    maSeriesRef.current = maSeries;
    emaSeriesRef.current = emaSeries;
    rsiSeriesRef.current = rsiSeries;
    macdSeriesRef.current = macdSeries;
    macdSignalRef.current = macdSignal;

    chart.subscribeCrosshairMove((param) => {
      if (!param.time) {
        setHoverOhlc(null);
        return;
      }
      const d = digitsRef.current;
      const cVal = param.seriesData.get(candleSeries) as
        | { open?: number; high?: number; low?: number; close?: number }
        | undefined;
      if (
        cVal &&
        typeof cVal.open === "number" &&
        typeof cVal.high === "number" &&
        typeof cVal.low === "number" &&
        typeof cVal.close === "number"
      ) {
        const pct =
          cVal.open !== 0 ? ((cVal.close - cVal.open) / cVal.open) * 100 : 0;
        setHoverOhlc({
          open: cVal.open.toFixed(d),
          high: cVal.high.toFixed(d),
          low: cVal.low.toFixed(d),
          close: cVal.close.toFixed(d),
          pct: `${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%`,
          up: cVal.close >= cVal.open,
        });
      }
    });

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

  const formattedCandles = useMemo<CandlestickData[]>(
    () =>
      candles.map((c) => ({
        time: Math.floor(new Date(c.open_time).getTime() / 1000) as Time,
        open: Number(c.open),
        high: Number(c.high),
        low: Number(c.low),
        close: Number(c.close),
      })),
    [candles]
  );

  const lineValues = useMemo<SingleValueData[]>(
    () => formattedCandles.map((c) => ({ time: c.time, value: c.close })),
    [formattedCandles]
  );

  const maData = useMemo(
    () =>
      showMA
        ? computeSMA(candles, 20).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : [],
    [candles, showMA]
  );

  const emaData = useMemo(
    () =>
      showEMA
        ? computeEMA(candles, 12).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : [],
    [candles, showEMA]
  );

  const rsiData = useMemo(
    () =>
      showRSI
        ? computeRSI(candles, 14).map((p) => ({
            time: p.time as Time,
            value: p.value,
          }))
        : [],
    [candles, showRSI]
  );

  const macdData = useMemo(
    () => (showMACD ? computeMACD(candles) : null),
    [candles, showMACD]
  );

  useEffect(() => {
    const cs = candleSeriesRef.current;
    const areaS = areaSeriesRef.current;
    const lineS = lineSeriesRef.current;
    if (!cs || !areaS || !lineS) return;

    const digits = activeInstrument?.digits ?? 5;
    const priceFormat = {
      type: "price" as const,
      precision: digits,
      minMove: Math.pow(10, -digits),
    };

    const showCandles = chartStyle === "candles" || chartStyle === "hollow";
    cs.applyOptions({
      visible: showCandles,
      upColor: chartStyle === "hollow" ? "transparent" : "#16c784",
      borderVisible: chartStyle === "hollow",
      borderUpColor: "#16c784",
      borderDownColor: "#ea3943",
      priceFormat,
    });
    areaS.applyOptions({ visible: chartStyle === "area", priceFormat });
    lineS.applyOptions({ visible: chartStyle === "line", priceFormat });

    cs.setData(formattedCandles);
    areaS.setData(chartStyle === "area" ? lineValues : []);
    lineS.setData(chartStyle === "line" ? lineValues : []);

    maSeriesRef.current?.setData(maData);
    emaSeriesRef.current?.setData(emaData);
    rsiSeriesRef.current?.setData(rsiData);
    if (macdData) {
      macdSeriesRef.current?.setData(
        macdData.macd.map((p) => ({ time: p.time as Time, value: p.value }))
      );
      macdSignalRef.current?.setData(
        macdData.signal.map((p) => ({ time: p.time as Time, value: p.value }))
      );
    } else {
      macdSeriesRef.current?.setData([]);
      macdSignalRef.current?.setData([]);
    }
  }, [
    formattedCandles,
    lineValues,
    chartStyle,
    activeInstrument,
    maData,
    emaData,
    rsiData,
    macdData,
  ]);

  // Draw open position Entry / SL / TP lines on chart like TradingView
  useEffect(() => {
    const targetSeries =
      chartStyle === "area"
        ? areaSeriesRef.current
        : chartStyle === "line"
        ? lineSeriesRef.current
        : candleSeriesRef.current;
    if (!targetSeries) return;

    for (const old of priceLinesRef.current) {
      try {
        candleSeriesRef.current?.removePriceLine(old);
        areaSeriesRef.current?.removePriceLine(old);
        lineSeriesRef.current?.removePriceLine(old);
      } catch {
        // ignore if already removed from other series
      }
    }
    priceLinesRef.current = [];

    const openForSym = positions.filter((p) => p.symbol === selectedSymbol);
    const created: IPriceLine[] = [];
    for (const p of openForSym) {
      const entry = Number(p.open_price);
      if (Number.isFinite(entry)) {
        created.push(
          targetSeries.createPriceLine({
            price: entry,
            color: p.side === "buy" ? "#16c784" : "#ea3943",
            lineWidth: 1,
            lineStyle: LineStyle.Solid,
            axisLabelVisible: true,
            title: `${p.side.toUpperCase()} ${p.volume}`,
          })
        );
      }
      if (p.stop_loss && Number.isFinite(Number(p.stop_loss))) {
        created.push(
          targetSeries.createPriceLine({
            price: Number(p.stop_loss),
            color: "#ea3943",
            lineWidth: 1,
            lineStyle: LineStyle.Dashed,
            axisLabelVisible: true,
            title: "SL",
          })
        );
      }
      if (p.take_profit && Number.isFinite(Number(p.take_profit))) {
        created.push(
          targetSeries.createPriceLine({
            price: Number(p.take_profit),
            color: "#38bdf8",
            lineWidth: 1,
            lineStyle: LineStyle.Dashed,
            axisLabelVisible: true,
            title: "TP",
          })
        );
      }
    }
    priceLinesRef.current = created;
  }, [positions, selectedSymbol, chartStyle]);

  // Live update last candle bar on incoming quote
  useEffect(() => {
    if (!activeQuote || candles.length === 0) return;
    const last = candles[candles.length - 1];
    if (last.symbol !== activeQuote.symbol) return;
    const mid = (Number(activeQuote.bid) + Number(activeQuote.ask)) / 2;
    if (!Number.isFinite(mid)) return;

    const time = Math.floor(new Date(last.open_time).getTime() / 1000) as Time;
    candleSeriesRef.current?.update({
      time,
      open: Number(last.open),
      high: Math.max(Number(last.high), mid),
      low: Math.min(Number(last.low), mid),
      close: mid,
    });
    if (chartStyle === "area") {
      areaSeriesRef.current?.update({ time, value: mid });
    } else if (chartStyle === "line") {
      lineSeriesRef.current?.update({ time, value: mid });
    }
  }, [activeQuote, candles, chartStyle]);

  const handleQuickOrder = async (side: Side) => {
    if (!activeQuote || activeQuote.stale || quickSending) return;
    setQuickSending(true);
    try {
      await placeOrder({
        symbol: selectedSymbol,
        side,
        type: "market",
        time_in_force: "gtc",
        volume: quickLots,
        max_slippage_points: 10,
      });
      pushAlert(
        "info",
        `Quick ${side.toUpperCase()} ${quickLots} ${selectedSymbol}`
      );
    } catch (err) {
      pushAlert("error", err instanceof Error ? err.message : "Order failed");
    } finally {
      setQuickSending(false);
    }
  };

  const digits = activeInstrument?.digits ?? 5;
  const lastCandle = candles[candles.length - 1];
  const fallbackLegend: OhlcLegend | null = useMemo(() => {
    if (!lastCandle) return null;
    const o = Number(lastCandle.open);
    const c = Number(lastCandle.close);
    const pct = Number.isFinite(o) && o !== 0 ? ((c - o) / o) * 100 : 0;
    return {
      open: lastCandle.open,
      high: lastCandle.high,
      low: lastCandle.low,
      close: lastCandle.close,
      pct: `${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%`,
      up: c >= o,
    };
  }, [lastCandle]);

  const activeLegend = hoverOhlc ?? fallbackLegend;

  return (
    <section className="panel chart-panel">
      <div className="panel-header">
        <div className="row-gap wrap">
          <h2>{selectedSymbol}</h2>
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
        </div>

        <div className="row-gap wrap">
          {(
            [
              ["candles", "Candles"],
              ["hollow", "Hollow"],
              ["area", "Area"],
              ["line", "Line"],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              className={`chip ${chartStyle === id ? "active" : ""}`}
              onClick={() => setChartStyle(id)}
            >
              {label}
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

      <div className="chart-stage">
        {activeLegend && (
          <div className="chart-legend">
            <strong>
              {selectedSymbol} · {selectedTimeframe} · SIM LP
            </strong>
            <span>
              O <span className={activeLegend.up ? "up" : "down"}>{activeLegend.open}</span>{" "}
              H <span className={activeLegend.up ? "up" : "down"}>{activeLegend.high}</span>{" "}
              L <span className={activeLegend.up ? "up" : "down"}>{activeLegend.low}</span>{" "}
              C <span className={activeLegend.up ? "up" : "down"}>{activeLegend.close}</span>{" "}
              <span className={activeLegend.up ? "up" : "down"}>
                ({activeLegend.pct})
              </span>
            </span>
          </div>
        )}

        {activeQuote && (
          <div className="quick-trade-bar">
            <button
              type="button"
              className="qt-sell"
              disabled={quickSending || activeQuote.stale}
              onClick={() => void handleQuickOrder("sell")}
              title="One-click Sell Market Order"
            >
              <span className="qt-label">SELL</span>
              <span className="qt-px">
                <PipPrice value={activeQuote.bid} digits={digits} />
              </span>
            </button>
            <div className="qt-mid">
              <select
                className="qt-lots"
                value={quickLots}
                onChange={(e) => setQuickLots(e.target.value)}
                aria-label="Quick trade lots"
              >
                <option value="0.01">0.01</option>
                <option value="0.10">0.10</option>
                <option value="0.50">0.50</option>
                <option value="1.00">1.00</option>
              </select>
              <span className="qt-spread">{activeQuote.spread_points} pts</span>
            </div>
            <button
              type="button"
              className="qt-buy"
              disabled={quickSending || activeQuote.stale}
              onClick={() => void handleQuickOrder("buy")}
              title="One-click Buy Market Order"
            >
              <span className="qt-label">BUY</span>
              <span className="qt-px">
                <PipPrice value={activeQuote.ask} digits={digits} />
              </span>
            </button>
          </div>
        )}

        <div ref={containerRef} className="chart-canvas" />
      </div>

      <div className="chart-bottom-strip">
        <div className="row-gap">
          <span className="muted">Quick TF:</span>
          {TIMEFRAMES.map((tf) => (
            <button
              key={`btm-${tf}`}
              type="button"
              className={`strip-btn ${selectedTimeframe === tf ? "active" : ""}`}
              onClick={() => setSelectedTimeframe(tf)}
            >
              {tf}
            </button>
          ))}
        </div>
        <div className="row-gap">
          <button
            type="button"
            className="strip-btn"
            onClick={() => chartRef.current?.timeScale().fitContent()}
            title="Fit all candles to viewport"
          >
            Auto Fit
          </button>
          <span className="mono muted">{utcNow} UTC</span>
        </div>
      </div>
    </section>
  );
}
