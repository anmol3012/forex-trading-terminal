import { useEffect, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { useTerminalStore } from "../store/useTerminalStore";
import type { OrderPreviewResponse, OrderType, Side, TimeInForce } from "../types/api";

export function OrderTicket() {
  const { selectedSymbol, q, previewOrder, placeOrder, pushAlert } =
    useTerminalStore(
      useShallow((s) => ({
        selectedSymbol: s.selectedSymbol,
        q: s.quotes[s.selectedSymbol],
        previewOrder: s.previewOrder,
        placeOrder: s.placeOrder,
        pushAlert: s.pushAlert,
      }))
    );

  const [side, setSide] = useState<Side>("buy");
  const [orderType, setOrderType] = useState<OrderType>("market");
  const [tif, setTif] = useState<TimeInForce>("gtc");
  const [volume, setVolume] = useState("0.10");
  const [limitPrice, setLimitPrice] = useState("");
  const [stopPrice, setStopPrice] = useState("");
  const [stopLoss, setStopLoss] = useState("");
  const [takeProfit, setTakeProfit] = useState("");
  const [slippage, setSlippage] = useState("10");
  const [preview, setPreview] = useState<OrderPreviewResponse | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  useEffect(() => {
    const numVol = Number(volume);
    if (!Number.isFinite(numVol) || numVol <= 0) return;

    const reqPrice =
      orderType === "limit"
        ? limitPrice || null
        : orderType === "stop"
        ? stopPrice || null
        : orderType === "stop_limit"
        ? limitPrice || stopPrice || null
        : null;

    const timer = window.setTimeout(() => {
      setPreviewLoading(true);
      setPreviewError(null);
      void previewOrder({
        symbol: selectedSymbol,
        side,
        type: orderType,
        volume,
        price: reqPrice,
      })
        .then((res) => {
          setPreview(res);
          setPreviewLoading(false);
        })
        .catch((err) => {
          setPreviewLoading(false);
          setPreviewError(
            err instanceof Error ? err.message : "Margin preview unavailable"
          );
        });
    }, 200);
    return () => window.clearTimeout(timer);
  }, [selectedSymbol, side, orderType, volume, limitPrice, stopPrice, previewOrder]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }
      if (e.key.toLowerCase() === "b") setSide("buy");
      if (e.key.toLowerCase() === "s") setSide("sell");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const handleSubmit = async (chosenSide: Side) => {
    setSide(chosenSide);
    setSubmitError(null);
    setSubmitting(true);
    try {
      await placeOrder({
        symbol: selectedSymbol,
        side: chosenSide,
        type: orderType,
        time_in_force: tif,
        volume,
        limit_price:
          orderType === "limit" || orderType === "stop_limit"
            ? limitPrice || null
            : null,
        stop_price:
          orderType === "stop" || orderType === "stop_limit"
            ? stopPrice || null
            : null,
        max_slippage_points: slippage ? Number(slippage) : null,
        stop_loss: stopLoss.trim() ? stopLoss.trim() : null,
        take_profit: takeProfit.trim() ? takeProfit.trim() : null,
      });
      pushAlert(
        "info",
        `Submitted ${chosenSide.toUpperCase()} ${volume} ${selectedSymbol} (${orderType})`
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Order failed";
      setSubmitError(msg);
      pushAlert("error", msg);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <section className="panel order-ticket">
      <div className="panel-header">
        <h2>Order Ticket — {selectedSymbol}</h2>
        <span className="muted">Keys: B / S</span>
      </div>

      <div className="stack-sm">
        <div className="grid-2">
          <label>
            <span>Type</span>
            <select
              value={orderType}
              onChange={(e) => setOrderType(e.target.value as OrderType)}
            >
              <option value="market">Market</option>
              <option value="limit">Limit</option>
              <option value="stop">Stop</option>
              <option value="stop_limit">Stop-Limit</option>
            </select>
          </label>
          <label>
            <span>Time in Force</span>
            <select
              value={tif}
              onChange={(e) => setTif(e.target.value as TimeInForce)}
            >
              <option value="gtc">GTC</option>
              <option value="ioc">IOC</option>
              <option value="fok">FOK</option>
              <option value="day">DAY</option>
            </select>
          </label>
        </div>

        <label>
          <span>Volume (Lots)</span>
          <div className="row-gap">
            <input
              type="text"
              value={volume}
              onChange={(e) => setVolume(e.target.value)}
            />
            {["0.01", "0.10", "0.50", "1.00"].map((preset) => (
              <button
                key={preset}
                type="button"
                className="chip"
                onClick={() => setVolume(preset)}
              >
                {preset}
              </button>
            ))}
          </div>
        </label>

        {(orderType === "limit" || orderType === "stop_limit") && (
          <label>
            <span>Limit Price</span>
            <input
              type="text"
              placeholder={q ? q.ask : "Price"}
              value={limitPrice}
              onChange={(e) => setLimitPrice(e.target.value)}
            />
          </label>
        )}

        {(orderType === "stop" || orderType === "stop_limit") && (
          <label>
            <span>Stop Trigger Price</span>
            <input
              type="text"
              placeholder={q ? q.bid : "Stop price"}
              value={stopPrice}
              onChange={(e) => setStopPrice(e.target.value)}
            />
          </label>
        )}

        <div className="grid-2">
          <label>
            <span>Stop Loss (SL)</span>
            <input
              type="text"
              placeholder="Optional"
              value={stopLoss}
              onChange={(e) => setStopLoss(e.target.value)}
            />
          </label>
          <label>
            <span>Take Profit (TP)</span>
            <input
              type="text"
              placeholder="Optional"
              value={takeProfit}
              onChange={(e) => setTakeProfit(e.target.value)}
            />
          </label>
        </div>

        <label>
          <span>Max Slippage (points)</span>
          <input
            type="number"
            min={0}
            value={slippage}
            onChange={(e) => setSlippage(e.target.value)}
          />
        </label>

        {previewLoading && !preview && (
          <div className="muted" style={{ fontSize: 12 }}>
            Calculating server margin preview...
          </div>
        )}

        {previewError && <div className="error-box">{previewError}</div>}

        {preview && (
          <div className={`preview-box ${preview.allowed ? "" : "preview-bad"}`}>
            <div className="row-between">
              <span>Est. Price</span>
              <strong>{preview.estimated_price}</strong>
            </div>
            <div className="row-between">
              <span>Required Margin</span>
              <strong>${preview.required_margin}</strong>
            </div>
            <div className="row-between">
              <span>Free Margin After</span>
              <strong>${preview.free_margin_after}</strong>
            </div>
            <div className="row-between">
              <span>Est. Commission</span>
              <span>${preview.estimated_commission}</span>
            </div>
            {!preview.allowed && preview.reject_reason && (
              <div className="error-text">{preview.reject_reason}</div>
            )}
          </div>
        )}

        {submitError && <div className="error-box">{submitError}</div>}

        <div className="grid-2">
          <button
            type="button"
            className="btn-sell"
            disabled={submitting || !q || q.stale}
            onClick={() => void handleSubmit("sell")}
          >
            {submitting ? "SENDING..." : `SELL ${q ? q.bid : "—"}`}
          </button>
          <button
            type="button"
            className="btn-buy"
            disabled={submitting || !q || q.stale}
            onClick={() => void handleSubmit("buy")}
          >
            {submitting ? "SENDING..." : `BUY ${q ? q.ask : "—"}`}
          </button>
        </div>
      </div>
    </section>
  );
}
