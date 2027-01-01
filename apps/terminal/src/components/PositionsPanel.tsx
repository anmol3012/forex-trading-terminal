import { useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { apiClient } from "../api/client";
import { useTerminalStore } from "../store/useTerminalStore";
import type { Position, StatementResponse } from "../types/api";

export function PositionsPanel() {
  const {
    positions,
    orders,
    executions,
    alerts,
    modifyPosition,
    closePosition,
    closeAllPositions,
    cancelOrder,
    pushAlert,
  } = useTerminalStore(
    useShallow((s) => ({
      positions: s.positions,
      orders: s.orders,
      executions: s.executions,
      alerts: s.alerts,
      modifyPosition: s.modifyPosition,
      closePosition: s.closePosition,
      closeAllPositions: s.closeAllPositions,
      cancelOrder: s.cancelOrder,
      pushAlert: s.pushAlert,
    }))
  );

  const [tab, setTab] = useState<"positions" | "orders" | "history" | "alerts">(
    "positions"
  );
  const [partialVols, setPartialVols] = useState<Record<string, string>>({});
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editSl, setEditSl] = useState("");
  const [editTp, setEditTp] = useState("");
  const [detailPos, setDetailPos] = useState<Position | null>(null);

  const runAction = async (fn: () => Promise<void>) => {
    try {
      await fn();
    } catch (err) {
      pushAlert("error", err instanceof Error ? err.message : "Action failed");
    }
  };

  const exportCsvStatement = async () => {
    try {
      const stmt = await apiClient.request<StatementResponse>(
        "GET",
        "/statements"
      );
      const rows = [
        [
          "ExecutionID",
          "OrderID",
          "Symbol",
          "Side",
          "Volume",
          "Price",
          "Commission",
          "ExecutedAt",
        ].join(","),
        ...stmt.executions.map((e) =>
          [
            e.id,
            e.order_id,
            e.symbol,
            e.side,
            e.volume,
            e.price,
            e.commission,
            e.executed_at,
          ].join(",")
        ),
      ];
      const blob = new Blob([rows.join("\n")], { type: "text/csv" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `forexpro-demo-statement-${new Date().toISOString().slice(0, 10)}.csv`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      pushAlert("error", err instanceof Error ? err.message : "Export failed");
    }
  };

  return (
    <section className="panel bottom-panel">
      <div className="panel-header">
        <div className="row-gap">
          <button
            type="button"
            className={`chip ${tab === "positions" ? "active" : ""}`}
            onClick={() => setTab("positions")}
          >
            Positions ({positions.length})
          </button>
          <button
            type="button"
            className={`chip ${tab === "orders" ? "active" : ""}`}
            onClick={() => setTab("orders")}
          >
            Orders ({orders.length})
          </button>
          <button
            type="button"
            className={`chip ${tab === "history" ? "active" : ""}`}
            onClick={() => setTab("history")}
          >
            History ({executions.length})
          </button>
          <button
            type="button"
            className={`chip ${tab === "alerts" ? "active" : ""}`}
            onClick={() => setTab("alerts")}
          >
            Alerts ({alerts.length})
          </button>
        </div>

        <div className="row-gap">
          <button
            type="button"
            className="chip"
            onClick={() => void exportCsvStatement()}
          >
            Export CSV
          </button>
          <button
            type="button"
            className="chip"
            onClick={() => window.print()}
          >
            Print / PDF
          </button>
          {positions.length > 0 && (
            <button
              type="button"
              className="btn-danger-sm"
              onClick={() => void runAction(closeAllPositions)}
            >
              Close All
            </button>
          )}
        </div>
      </div>

      <div className="table-scroll">
        {tab === "positions" && (
          <table className="data-table">
            <thead>
              <tr>
                <th>ID</th>
                <th>Symbol</th>
                <th>Side</th>
                <th className="num">Volume</th>
                <th className="num">Open</th>
                <th className="num">Current</th>
                <th className="num">SL / TP</th>
                <th className="num">Unrealized P&L</th>
                <th>Actions</th>
              </tr>
            </thead>
            <tbody>
              {positions.length === 0 ? (
                <tr>
                  <td colSpan={9} className="muted center">
                    No open positions
                  </td>
                </tr>
              ) : (
                positions.map((p) => {
                  const pnlNum = Number(p.unrealized_pnl);
                  const isEditing = editingId === p.id;
                  return (
                    <tr key={p.id}>
                      <td className="mono">{p.id.slice(0, 10)}</td>
                      <td>{p.symbol}</td>
                      <td className={p.side === "buy" ? "up" : "down"}>
                        {p.side.toUpperCase()}
                      </td>
                      <td className="num">{p.volume}</td>
                      <td className="num">{p.open_price}</td>
                      <td className="num">{p.current_price}</td>
                      <td className="num">
                        {isEditing ? (
                          <div className="row-gap">
                            <input
                              className="mini-input"
                              placeholder="SL"
                              value={editSl}
                              onChange={(e) => setEditSl(e.target.value)}
                            />
                            <input
                              className="mini-input"
                              placeholder="TP"
                              value={editTp}
                              onChange={(e) => setEditTp(e.target.value)}
                            />
                            <button
                              type="button"
                              className="chip active"
                              onClick={() => {
                                void runAction(() =>
                                  modifyPosition(
                                    p.id,
                                    editSl.trim() || null,
                                    editTp.trim() || null
                                  )
                                );
                                setEditingId(null);
                              }}
                            >
                              Save
                            </button>
                          </div>
                        ) : (
                          <span>
                            {p.stop_loss ?? "—"} / {p.take_profit ?? "—"}
                          </span>
                        )}
                      </td>
                      <td className={`num ${pnlNum >= 0 ? "up" : "down"}`}>
                        ${p.unrealized_pnl}
                      </td>
                      <td>
                        <div className="row-gap">
                          <button
                            type="button"
                            className="chip"
                            onClick={() => setDetailPos(p)}
                          >
                            Details
                          </button>
                          <button
                            type="button"
                            className="chip"
                            onClick={() => {
                              setEditingId(p.id);
                              setEditSl(p.stop_loss ?? "");
                              setEditTp(p.take_profit ?? "");
                            }}
                          >
                            SL/TP
                          </button>
                          <input
                            className="mini-input"
                            placeholder={p.volume}
                            value={partialVols[p.id] ?? ""}
                            onChange={(e) =>
                              setPartialVols((prev) => ({
                                ...prev,
                                [p.id]: e.target.value,
                              }))
                            }
                            title="Partial close lots"
                          />
                          <button
                            type="button"
                            className="btn-danger-sm"
                            onClick={() =>
                              void runAction(() =>
                                closePosition(
                                  p.id,
                                  partialVols[p.id]?.trim() || undefined
                                )
                              )
                            }
                          >
                            {partialVols[p.id]?.trim() ? "Partial" : "Close"}
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        )}

        {tab === "orders" && (
          <table className="data-table">
            <thead>
              <tr>
                <th>Order ID</th>
                <th>Symbol</th>
                <th>Side</th>
                <th>Type</th>
                <th className="num">Vol / Filled</th>
                <th className="num">Avg Price</th>
                <th>Status</th>
                <th>Action</th>
              </tr>
            </thead>
            <tbody>
              {orders.length === 0 ? (
                <tr>
                  <td colSpan={8} className="muted center">
                    No orders placed yet
                  </td>
                </tr>
              ) : (
                orders.map((o) => (
                  <tr key={o.id}>
                    <td className="mono">{o.id.slice(0, 12)}</td>
                    <td>{o.symbol}</td>
                    <td className={o.side === "buy" ? "up" : "down"}>
                      {o.side.toUpperCase()}
                    </td>
                    <td>{o.type}</td>
                    <td className="num">
                      {o.volume} / {o.filled_volume}
                    </td>
                    <td className="num">{o.avg_fill_price ?? "—"}</td>
                    <td>
                      {o.status}
                      {o.reject_reason ? ` (${o.reject_reason})` : ""}
                    </td>
                    <td>
                      {!["filled", "rejected", "cancelled"].includes(o.status) && (
                        <button
                          type="button"
                          className="btn-danger-sm"
                          onClick={() => void runAction(() => cancelOrder(o.id))}
                        >
                          Cancel
                        </button>
                      )}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        )}

        {tab === "history" && (
          <table className="data-table">
            <thead>
              <tr>
                <th>Exec ID</th>
                <th>Order ID</th>
                <th>Symbol</th>
                <th>Side</th>
                <th className="num">Volume</th>
                <th className="num">Price</th>
                <th className="num">Commission</th>
                <th>Time (UTC)</th>
              </tr>
            </thead>
            <tbody>
              {executions.length === 0 ? (
                <tr>
                  <td colSpan={8} className="muted center">
                    No executions recorded yet
                  </td>
                </tr>
              ) : (
                executions.map((ex) => (
                  <tr key={ex.id}>
                    <td className="mono">{ex.id.slice(0, 12)}</td>
                    <td className="mono">{ex.order_id.slice(0, 12)}</td>
                    <td>{ex.symbol}</td>
                    <td className={ex.side === "buy" ? "up" : "down"}>
                      {ex.side.toUpperCase()}
                    </td>
                    <td className="num">{ex.volume}</td>
                    <td className="num">{ex.price}</td>
                    <td className="num">${ex.commission}</td>
                    <td className="muted">{ex.executed_at}</td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        )}

        {tab === "alerts" && (
          <div className="alerts-list">
            {alerts.length === 0 ? (
              <div className="muted center">No alerts yet</div>
            ) : (
              alerts.map((a) => (
                <div key={a.id} className={`alert-row alert-${a.level}`}>
                  <span className="muted">{a.ts}</span>
                  <span>{a.message}</span>
                </div>
              ))
            )}
          </div>
        )}
      </div>

      {detailPos && (
        <div className="modal-backdrop" onClick={() => setDetailPos(null)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div className="panel-header">
              <h2>Position Details — {detailPos.symbol}</h2>
              <button
                type="button"
                className="chip"
                onClick={() => setDetailPos(null)}
              >
                Close
              </button>
            </div>
            <div className="grid-2">
              <div>
                <div className="muted">Position ID</div>
                <div className="mono">{detailPos.id}</div>
              </div>
              <div>
                <div className="muted">Side / Volume</div>
                <div>
                  {detailPos.side.toUpperCase()} {detailPos.volume} lots
                </div>
              </div>
              <div>
                <div className="muted">Open Price / Current Price</div>
                <div>
                  {detailPos.open_price} / {detailPos.current_price}
                </div>
              </div>
              <div>
                <div className="muted">Unrealized / Realized P&L</div>
                <div>
                  ${detailPos.unrealized_pnl} / ${detailPos.realized_pnl}
                </div>
              </div>
              <div>
                <div className="muted">Stop Loss / Take Profit</div>
                <div>
                  {detailPos.stop_loss ?? "—"} / {detailPos.take_profit ?? "—"}
                </div>
              </div>
              <div>
                <div className="muted">Opened (UTC)</div>
                <div>{detailPos.opened_at}</div>
              </div>
            </div>
            <h3 style={{ marginTop: 14, marginBottom: 6, fontSize: 13 }}>
              Recent Symbol Executions
            </h3>
            <table className="data-table">
              <thead>
                <tr>
                  <th>Exec ID</th>
                  <th>Side</th>
                  <th className="num">Vol</th>
                  <th className="num">Price</th>
                  <th className="num">Comm</th>
                </tr>
              </thead>
              <tbody>
                {executions
                  .filter((e) => e.symbol === detailPos.symbol)
                  .slice(0, 5)
                  .map((ex) => (
                    <tr key={ex.id}>
                      <td className="mono">{ex.id.slice(0, 12)}</td>
                      <td>{ex.side.toUpperCase()}</td>
                      <td className="num">{ex.volume}</td>
                      <td className="num">{ex.price}</td>
                      <td className="num">${ex.commission}</td>
                    </tr>
                  ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </section>
  );
}
