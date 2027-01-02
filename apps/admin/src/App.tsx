import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type FormEvent,
} from "react";

interface AdminOverview {
  environment: string;
  global_kill_switch: boolean;
  max_total_exposure_lots: string;
  max_price_deviation_points: number;
  max_orders_per_minute: number;
  stale_quote_max_age_ms: number;
  lp_statuses: Array<{
    lp_id: string;
    connected: boolean;
    fill_ratio_pct: string;
    avg_latency_ms: number;
    active_symbols: string[];
  }>;
  symbol_exposure: Array<{
    symbol: string;
    net_lots: string;
    buy_lots: string;
    sell_lots: string;
  }>;
}

interface AdminPosition {
  id: string;
  account_id: string;
  symbol: string;
  side: "buy" | "sell";
  volume: string;
  open_price: string;
  current_price: string;
  stop_loss: string | null;
  take_profit: string | null;
  unrealized_pnl: string;
  opened_at: string;
}

interface Instrument {
  symbol: string;
  digits: number;
  min_lot: string;
  markup_points: number;
  max_lot: string;
  trading_enabled: boolean;
}

interface Quote {
  symbol: string;
  bid: string;
  ask: string;
  spread_points: number;
  stale: boolean;
}

interface AuditEntry {
  id: number;
  actor_user_id: string | null;
  action: string;
  target_type: string;
  target_id: string | null;
  details_json: Record<string, unknown>;
  created_at: string;
}

type AdminTab = "overview" | "positions" | "instruments" | "audit";

const RENDER_DEFAULT_API = "https://forex-trading-terminal.onrender.com";

function defaultApiBase(): string {
  const envBase = (
    import.meta as { env?: Record<string, string | undefined> }
  ).env?.VITE_API_BASE;
  if (envBase && envBase.trim()) {
    return envBase.trim().replace(/\/+$/, "");
  }
  if (typeof window !== "undefined") {
    const { hostname, protocol } = window.location;
    if (
      protocol !== "tauri:" &&
      hostname !== "localhost" &&
      hostname !== "127.0.0.1" &&
      hostname !== "tauri.localhost"
    ) {
      return RENDER_DEFAULT_API;
    }
  }
  return "http://127.0.0.1:8080";
}

export function App() {
  const [apiBase, setApiBase] = useState(defaultApiBase);
  const [email, setEmail] = useState("admin@demo.forexpro.local");
  const [password, setPassword] = useState("DemoAdmin#2026");
  const [token, setToken] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [loadingLogin, setLoadingLogin] = useState(false);

  const [tab, setTab] = useState<AdminTab>("overview");
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [utcNow, setUtcNow] = useState(() =>
    new Date().toISOString().slice(11, 19)
  );

  const [overview, setOverview] = useState<AdminOverview | null>(null);
  const [positions, setPositions] = useState<AdminPosition[]>([]);
  const [instruments, setInstruments] = useState<Instrument[]>([]);
  const [quotes, setQuotes] = useState<Record<string, Quote>>({});
  const [audit, setAudit] = useState<AuditEntry[]>([]);

  // Risk limits draft
  const [riskDraft, setRiskDraft] = useState({
    maxExposure: "",
    maxDev: "",
    maxRate: "",
    staleMs: "",
  });
  const [savingRisk, setSavingRisk] = useState(false);
  const [killReason, setKillReason] = useState("");

  // Instrument edits
  const [instDrafts, setInstDrafts] = useState<
    Record<string, { markup: string; maxLot: string }>
  >({});
  const [savingSymbol, setSavingSymbol] = useState<string | null>(null);

  // Filters
  const [posSearch, setPosSearch] = useState("");
  const [posSide, setPosSide] = useState<"all" | "buy" | "sell">("all");
  const [auditSearch, setAuditSearch] = useState("");
  const [auditActionFilter, setAuditActionFilter] = useState("ALL");

  useEffect(() => {
    const id = window.setInterval(() => {
      setUtcNow(new Date().toISOString().slice(11, 19));
    }, 1000);
    return () => window.clearInterval(id);
  }, []);

  const api = useCallback(
    async <T,>(method: string, path: string, body?: unknown): Promise<T> => {
      const headers: Record<string, string> = {};
      if (body !== undefined) headers["Content-Type"] = "application/json";
      if (token) headers["Authorization"] = `Bearer ${token}`;
      let res: Response;
      try {
        res = await fetch(`${apiBase.replace(/\/+$/, "")}/api/v1${path}`, {
          method,
          headers,
          body: body !== undefined ? JSON.stringify(body) : undefined,
        });
      } catch {
        throw new Error(
          `Cannot reach backend API at ${apiBase}. Start the Rust server with "pnpm dev:server" or check your Render URL.`
        );
      }
      const text = await res.text();
      let json: Record<string, unknown> & { error?: { message?: string } } = {};
      if (text.trim()) {
        try {
          json = JSON.parse(text) as Record<string, unknown> & {
            error?: { message?: string };
          };
        } catch {
          if (!res.ok) {
            throw new Error(`HTTP ${res.status}: ${text.slice(0, 200)}`);
          }
          throw new Error(`Unexpected non-JSON response (HTTP ${res.status})`);
        }
      }
      if (!res.ok) {
        throw new Error(json?.error?.message ?? `HTTP ${res.status}`);
      }
      return json as T;
    },
    [apiBase, token]
  );

  const refreshAll = useCallback(async () => {
    if (!token) return;
    try {
      const [ov, pos, inst, qList, logs] = await Promise.all([
        api<AdminOverview>("GET", "/admin/overview"),
        api<AdminPosition[]>("GET", "/admin/positions"),
        api<Instrument[]>("GET", "/instruments"),
        api<Quote[]>("GET", "/quotes"),
        api<AuditEntry[]>("GET", "/admin/audit-log"),
      ]);
      setOverview(ov);
      setPositions(pos);
      setInstruments(inst);
      const qMap: Record<string, Quote> = {};
      for (const q of qList) qMap[q.symbol] = q;
      setQuotes(qMap);
      setAudit(logs);
      setError(null);

      setRiskDraft((prev) =>
        prev.maxExposure
          ? prev
          : {
              maxExposure: ov.max_total_exposure_lots,
              maxDev: String(ov.max_price_deviation_points),
              maxRate: String(ov.max_orders_per_minute),
              staleMs: String(ov.stale_quote_max_age_ms),
            }
      );

      setInstDrafts((prev) => {
        if (Object.keys(prev).length > 0) return prev;
        const init: Record<string, { markup: string; maxLot: string }> = {};
        for (const i of inst) {
          init[i.symbol] = {
            markup: String(i.markup_points),
            maxLot: i.max_lot,
          };
        }
        return init;
      });
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to load admin telemetry"
      );
    }
  }, [api, token]);

  useEffect(() => {
    if (!token) return;
    void refreshAll();
    if (!autoRefresh) return;
    const id = window.setInterval(() => void refreshAll(), 3000);
    return () => window.clearInterval(id);
  }, [token, autoRefresh, refreshAll]);

  const handleLogin = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoadingLogin(true);
    try {
      let resp: Response;
      try {
        resp = await fetch(
          `${apiBase.replace(/\/+$/, "")}/api/v1/auth/login`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              email,
              password,
              device_name: "Admin Risk Console",
              platform: "web",
            }),
          }
        );
      } catch {
        throw new Error(
          `Cannot reach backend API at ${apiBase}. Start the Rust server with "pnpm dev:server" or check your Render URL.`
        );
      }
      const data = await resp.json();
      if (!resp.ok) {
        throw new Error(data?.error?.message ?? "Authentication failed");
      }
      setToken(data.access_token);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Login failed");
    } finally {
      setLoadingLogin(false);
    }
  };

  const flashNotice = (msg: string) => {
    setNotice(msg);
    window.setTimeout(() => {
      setNotice((cur) => (cur === msg ? null : cur));
    }, 4000);
  };

  const toggleKillSwitch = async () => {
    if (!overview) return;
    setError(null);
    try {
      const next = !overview.global_kill_switch;
      const reason =
        killReason.trim() ||
        (next ? "Operator emergency trading halt" : "Operator resumed trading");
      const updated = await api<AdminOverview>("POST", "/admin/kill-switch", {
        enabled: next,
        reason,
      });
      setOverview(updated);
      setKillReason("");
      flashNotice(
        next
          ? "Global Kill Switch ACTIVATED — new orders halted."
          : "Global Kill Switch DISABLED — trading resumed."
      );
      await refreshAll();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to update kill switch"
      );
    }
  };

  const saveRiskLimits = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setSavingRisk(true);
    try {
      const updated = await api<AdminOverview>("PATCH", "/admin/risk-limits", {
        max_total_exposure_lots: riskDraft.maxExposure.trim(),
        max_price_deviation_points: Number(riskDraft.maxDev),
        max_orders_per_minute: Number(riskDraft.maxRate),
        stale_quote_max_age_ms: Number(riskDraft.staleMs),
      });
      setOverview(updated);
      setRiskDraft({
        maxExposure: updated.max_total_exposure_lots,
        maxDev: String(updated.max_price_deviation_points),
        maxRate: String(updated.max_orders_per_minute),
        staleMs: String(updated.stale_quote_max_age_ms),
      });
      flashNotice("Global risk limits updated.");
      await refreshAll();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to update risk limits"
      );
    } finally {
      setSavingRisk(false);
    }
  };

  const toggleSymbol = async (inst: Instrument) => {
    setError(null);
    setSavingSymbol(inst.symbol);
    try {
      await api("PATCH", `/admin/instruments/${inst.symbol}`, {
        trading_enabled: !inst.trading_enabled,
      });
      flashNotice(
        `${inst.symbol} trading ${!inst.trading_enabled ? "enabled" : "disabled"}.`
      );
      await refreshAll();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update symbol");
    } finally {
      setSavingSymbol(null);
    }
  };

  const saveInstrumentConfig = async (sym: string) => {
    const draft = instDrafts[sym];
    if (!draft) return;
    setError(null);
    setSavingSymbol(sym);
    try {
      await api("PATCH", `/admin/instruments/${sym}`, {
        markup_points: Number(draft.markup),
        max_lot: draft.maxLot.trim(),
      });
      flashNotice(`Saved ${sym} markup & max lot.`);
      await refreshAll();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : `Failed to update ${sym}`
      );
    } finally {
      setSavingSymbol(null);
    }
  };

  const forceClosePosition = async (pos: AdminPosition) => {
    setError(null);
    try {
      await api("POST", `/admin/positions/${encodeURIComponent(pos.id)}/close`);
      flashNotice(
        `Force close submitted for ${pos.side.toUpperCase()} ${pos.volume} ${pos.symbol}`
      );
      window.setTimeout(() => void refreshAll(), 250);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to force-close position"
      );
    }
  };

  const exportAuditCsv = () => {
    const rows = [
      ["ID", "Action", "Actor", "TargetType", "TargetID", "Details", "TimeUTC"].join(
        ","
      ),
      ...filteredAudit.map((a) =>
        [
          a.id,
          a.action,
          a.actor_user_id ?? "system",
          a.target_type,
          a.target_id ?? "",
          `"${JSON.stringify(a.details_json).replace(/"/g, '""')}"`,
          a.created_at,
        ].join(",")
      ),
    ];
    const blob = new Blob([rows.join("\n")], { type: "text/csv" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `forexpro-audit-${new Date().toISOString().slice(0, 10)}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const totalFloatingPnl = useMemo(
    () =>
      positions.reduce((acc, p) => acc + Number(p.unrealized_pnl || 0), 0),
    [positions]
  );

  const totalGrossLots = useMemo(
    () =>
      (overview?.symbol_exposure ?? []).reduce(
        (acc, e) => acc + Number(e.buy_lots) + Number(e.sell_lots),
        0
      ),
    [overview]
  );

  const maxExposureBar = useMemo(() => {
    let max = 0.01;
    for (const e of overview?.symbol_exposure ?? []) {
      max = Math.max(max, Number(e.buy_lots), Number(e.sell_lots));
    }
    return max;
  }, [overview]);

  const filteredPositions = useMemo(() => {
    const q = posSearch.trim().toLowerCase();
    return positions.filter((p) => {
      if (posSide !== "all" && p.side !== posSide) return false;
      if (!q) return true;
      return (
        p.symbol.toLowerCase().includes(q) ||
        p.account_id.toLowerCase().includes(q) ||
        p.id.toLowerCase().includes(q)
      );
    });
  }, [positions, posSearch, posSide]);

  const auditActions = useMemo(
    () => ["ALL", ...Array.from(new Set(audit.map((a) => a.action))).sort()],
    [audit]
  );

  const filteredAudit = useMemo(() => {
    const q = auditSearch.trim().toLowerCase();
    return audit.filter((a) => {
      if (auditActionFilter !== "ALL" && a.action !== auditActionFilter) {
        return false;
      }
      if (!q) return true;
      return (
        a.action.toLowerCase().includes(q) ||
        (a.target_id ?? "").toLowerCase().includes(q) ||
        JSON.stringify(a.details_json).toLowerCase().includes(q)
      );
    });
  }, [audit, auditSearch, auditActionFilter]);

  if (!token) {
    return (
      <div className="login-wrap">
        <form className="card login-card stack" onSubmit={handleLogin}>
          <span className="demo-tag">DEMO ADMIN & RISK DESK</span>
          <h1>ForexPro Risk Console</h1>
          <p className="muted" style={{ margin: 0 }}>
            Real-time exposure monitoring, global kill switch, markup governance,
            and position risk overrides
          </p>
          <label>
            API Base URL
            <input
              type="url"
              value={apiBase}
              onChange={(e) => setApiBase(e.target.value)}
              required
            />
          </label>
          <label>
            Admin Email
            <input
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              required
            />
          </label>
          <label>
            Password
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
          </label>
          {error && <div className="err-banner">{error}</div>}
          <button type="submit" className="btn-primary" disabled={loadingLogin}>
            {loadingLogin ? "Authenticating..." : "Sign In to Risk Console"}
          </button>
          <div className="demo-hint muted">
            Seeded Admin: <code>admin@demo.forexpro.local</code> /{" "}
            <code>DemoAdmin#2026</code>
          </div>
        </form>
      </div>
    );
  }

  const connectedLps =
    overview?.lp_statuses.filter((l) => l.connected).length ?? 0;
  const totalLps = overview?.lp_statuses.length ?? 0;
  const enabledSymbols = instruments.filter((i) => i.trading_enabled).length;

  return (
    <div className="admin-shell">
      <header className="top">
        <div className="row wrap">
          <span className="demo-tag">DEMO ENVIRONMENT</span>
          <strong>ForexPro Risk & Admin Console</strong>
          <button
            type="button"
            className={`live-pill ${autoRefresh ? "on" : ""}`}
            onClick={() => setAutoRefresh((v) => !v)}
            title="Toggle 3s auto-refresh"
          >
            {autoRefresh ? "LIVE 3s" : "PAUSED"}
          </button>
          <span className="mono muted">{utcNow} UTC</span>
        </div>

        <div className="row wrap">
          <input
            className="reason-input"
            placeholder="Kill switch reason (optional)..."
            value={killReason}
            onChange={(e) => setKillReason(e.target.value)}
          />
          {overview && (
            <button
              type="button"
              className={overview.global_kill_switch ? "btn-safe" : "btn-kill"}
              onClick={() => void toggleKillSwitch()}
            >
              {overview.global_kill_switch
                ? "KILL SWITCH ACTIVE — RESUME TRADING"
                : "ACTIVATE GLOBAL KILL SWITCH"}
            </button>
          )}
          <button
            type="button"
            className="btn-sec"
            onClick={() => void refreshAll()}
          >
            Refresh
          </button>
          <button
            type="button"
            className="btn-sec"
            onClick={() => {
              setToken(null);
              setOverview(null);
              setPositions([]);
            }}
          >
            Logout
          </button>
        </div>
      </header>

      {error && <div className="err-banner">{error}</div>}
      {notice && <div className="ok-banner">{notice}</div>}

      <section className="kpi-grid">
        <div
          className={`kpi-card ${
            overview?.global_kill_switch ? "kpi-danger" : "kpi-ok"
          }`}
        >
          <div className="kpi-label">Execution Engine</div>
          <div className="kpi-val">
            {overview?.global_kill_switch ? "HALTED" : "ACTIVE"}
          </div>
          <div className="kpi-sub">
            Limit: {overview?.max_orders_per_minute ?? "—"} ord/min ·{" "}
            {overview?.max_total_exposure_lots ?? "—"} max lots
          </div>
        </div>

        <div className="kpi-card">
          <div className="kpi-label">LP Feed & Latency</div>
          <div className="kpi-val">
            {connectedLps} / {totalLps} ONLINE
          </div>
          <div className="kpi-sub">
            {overview?.lp_statuses[0]
              ? `${overview.lp_statuses[0].lp_id} · ${overview.lp_statuses[0].avg_latency_ms} ms avg · ${overview.lp_statuses[0].fill_ratio_pct}% fills`
              : "Loading LP telemetry..."}
          </div>
        </div>

        <div className="kpi-card">
          <div className="kpi-label">Open Risk Book</div>
          <div className="kpi-val">
            {positions.length} pos ({totalGrossLots.toFixed(2)} lots)
          </div>
          <div
            className={`kpi-sub ${totalFloatingPnl >= 0 ? "ok" : "err"}`}
          >
            Client Floating P&L:{" "}
            {totalFloatingPnl >= 0 ? "+" : ""}${totalFloatingPnl.toFixed(2)}
          </div>
        </div>

        <div className="kpi-card">
          <div className="kpi-label">Instruments & Audit</div>
          <div className="kpi-val">
            {enabledSymbols} / {instruments.length} Tradable
          </div>
          <div className="kpi-sub">{audit.length} audit events logged</div>
        </div>
      </section>

      <nav className="admin-tabs">
        {(
          [
            ["overview", "Exposure & Risk Limits"],
            ["positions", `Open Risk Book (${positions.length})`],
            ["instruments", `Instruments & Markups (${instruments.length})`],
            ["audit", `Audit Trail (${audit.length})`],
          ] as const
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            className={`admin-tab ${tab === id ? "active" : ""}`}
            onClick={() => setTab(id)}
          >
            {label}
          </button>
        ))}
      </nav>

      {tab === "overview" && (
        <div className="grid">
          <section className="card">
            <div className="card-head">
              <h2>Symbol Exposure & Netting Heatmap</h2>
              <span className="muted">Buy vs Sell lots</span>
            </div>
            {overview?.symbol_exposure.length ? (
              <div className="exp-list">
                {overview.symbol_exposure.map((e) => {
                  const buy = Number(e.buy_lots);
                  const sell = Number(e.sell_lots);
                  const net = Number(e.net_lots);
                  return (
                    <div key={e.symbol} className="exp-row">
                      <div className="row-between">
                        <strong>{e.symbol}</strong>
                        <span
                          className={`mono ${
                            net > 0 ? "ok" : net < 0 ? "err" : "muted"
                          }`}
                        >
                          Net {net > 0 ? "+" : ""}
                          {e.net_lots} lots
                        </span>
                      </div>
                      <div className="exp-bars">
                        <div className="exp-bar-wrap">
                          <div
                            className="exp-bar-buy"
                            style={{
                              width: `${Math.min(100, (buy / maxExposureBar) * 100)}%`,
                            }}
                          />
                        </div>
                        <div className="exp-bar-wrap">
                          <div
                            className="exp-bar-sell"
                            style={{
                              width: `${Math.min(100, (sell / maxExposureBar) * 100)}%`,
                            }}
                          />
                        </div>
                      </div>
                      <div className="row-between muted" style={{ fontSize: 11 }}>
                        <span>Buy: {e.buy_lots}</span>
                        <span>Sell: {e.sell_lots}</span>
                      </div>
                    </div>
                  );
                })}
              </div>
            ) : (
              <div className="muted empty-box">
                No open position exposure across any symbol right now.
              </div>
            )}
          </section>

          <section className="card">
            <div className="card-head">
              <h2>Global Pre-Trade Risk Limits</h2>
              <span className="muted">PATCH /api/v1/admin/risk-limits</span>
            </div>
            <form onSubmit={saveRiskLimits} className="risk-form">
              <label>
                Max Total Exposure (Lots)
                <input
                  type="text"
                  value={riskDraft.maxExposure}
                  onChange={(e) =>
                    setRiskDraft((d) => ({ ...d, maxExposure: e.target.value }))
                  }
                  required
                />
              </label>
              <label>
                Max Price Deviation (Points)
                <input
                  type="number"
                  min={1}
                  value={riskDraft.maxDev}
                  onChange={(e) =>
                    setRiskDraft((d) => ({ ...d, maxDev: e.target.value }))
                  }
                  required
                />
              </label>
              <label>
                Max Orders Per Minute (per account)
                <input
                  type="number"
                  min={1}
                  value={riskDraft.maxRate}
                  onChange={(e) =>
                    setRiskDraft((d) => ({ ...d, maxRate: e.target.value }))
                  }
                  required
                />
              </label>
              <label>
                Stale Quote Max Age (ms)
                <input
                  type="number"
                  min={200}
                  value={riskDraft.staleMs}
                  onChange={(e) =>
                    setRiskDraft((d) => ({ ...d, staleMs: e.target.value }))
                  }
                  required
                />
              </label>
              <button
                type="submit"
                className="btn-primary"
                disabled={savingRisk}
              >
                {savingRisk ? "Saving..." : "Apply Risk Limits Live"}
              </button>
            </form>
          </section>

          <section className="card span-2">
            <div className="card-head">
              <h2>Liquidity Provider Status & Smart Order Routing</h2>
              <span className="muted">Real-time execution telemetry</span>
            </div>
            <table>
              <thead>
                <tr>
                  <th>LP ID</th>
                  <th>State</th>
                  <th>Fill Ratio</th>
                  <th>Avg Latency</th>
                  <th>Subscribed Symbols</th>
                </tr>
              </thead>
              <tbody>
                {overview?.lp_statuses.map((lp) => {
                  const pct = Math.max(
                    0,
                    Math.min(100, Number(lp.fill_ratio_pct) || 0)
                  );
                  return (
                    <tr key={lp.lp_id}>
                      <td className="mono">{lp.lp_id}</td>
                      <td className={lp.connected ? "ok" : "err"}>
                        ● {lp.connected ? "CONNECTED" : "DISCONNECTED"}
                      </td>
                      <td>
                        <div className="row">
                          <div className="ratio-track">
                            <div
                              className="ratio-fill"
                              style={{ width: `${pct}%` }}
                            />
                          </div>
                          <span>{lp.fill_ratio_pct}%</span>
                        </div>
                      </td>
                      <td className="mono">{lp.avg_latency_ms} ms</td>
                      <td>
                        <div className="row wrap">
                          {lp.active_symbols.map((s) => (
                            <span key={s} className="sym-chip">
                              {s}
                            </span>
                          ))}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </section>
        </div>
      )}

      {tab === "positions" && (
        <section className="card">
          <div className="card-head">
            <h2>Live Open Risk Book (All Accounts)</h2>
            <div className="row wrap">
              <input
                className="filter-input"
                placeholder="Filter account, symbol, or ID..."
                value={posSearch}
                onChange={(e) => setPosSearch(e.target.value)}
              />
              {(["all", "buy", "sell"] as const).map((s) => (
                <button
                  key={s}
                  type="button"
                  className={`btn-sec ${posSide === s ? "btn-active" : ""}`}
                  onClick={() => setPosSide(s)}
                >
                  {s.toUpperCase()}
                </button>
              ))}
            </div>
          </div>

          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Position ID</th>
                  <th>Account</th>
                  <th>Symbol</th>
                  <th>Side</th>
                  <th className="num">Lots</th>
                  <th className="num">Entry</th>
                  <th className="num">Mark</th>
                  <th className="num">SL / TP</th>
                  <th className="num">Floating P&L</th>
                  <th>Risk Action</th>
                </tr>
              </thead>
              <tbody>
                {filteredPositions.length === 0 ? (
                  <tr>
                    <td colSpan={10} className="muted empty-cell">
                      No matching open positions
                    </td>
                  </tr>
                ) : (
                  filteredPositions.map((p) => {
                    const pnl = Number(p.unrealized_pnl);
                    return (
                      <tr key={p.id}>
                        <td className="mono">{p.id.slice(0, 12)}</td>
                        <td className="mono">{p.account_id}</td>
                        <td>
                          <strong>{p.symbol}</strong>
                        </td>
                        <td className={p.side === "buy" ? "ok" : "err"}>
                          {p.side.toUpperCase()}
                        </td>
                        <td className="num mono">{p.volume}</td>
                        <td className="num mono">{p.open_price}</td>
                        <td className="num mono">{p.current_price}</td>
                        <td className="num mono">
                          {p.stop_loss ?? "—"} / {p.take_profit ?? "—"}
                        </td>
                        <td className={`num mono ${pnl >= 0 ? "ok" : "err"}`}>
                          {pnl >= 0 ? "+" : ""}${p.unrealized_pnl}
                        </td>
                        <td>
                          <button
                            type="button"
                            className="btn-kill-sm"
                            onClick={() => void forceClosePosition(p)}
                          >
                            Force Close
                          </button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {tab === "instruments" && (
        <section className="card">
          <div className="card-head">
            <h2>Instruments, Spreads & Markup Governance</h2>
            <span className="muted">
              Inline markup_points & max_lot controls
            </span>
          </div>
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Symbol</th>
                  <th className="num">Live Bid / Ask</th>
                  <th className="num">Spread</th>
                  <th>Markup (pts)</th>
                  <th>Max Lot</th>
                  <th>Status</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {instruments.map((inst) => {
                  const q = quotes[inst.symbol];
                  const draft = instDrafts[inst.symbol] ?? {
                    markup: String(inst.markup_points),
                    maxLot: inst.max_lot,
                  };
                  const busy = savingSymbol === inst.symbol;
                  return (
                    <tr key={inst.symbol}>
                      <td>
                        <strong>{inst.symbol}</strong>
                      </td>
                      <td className="num mono">
                        {q ? `${q.bid} / ${q.ask}` : "—"}
                      </td>
                      <td className="num muted">
                        {q ? `${q.spread_points} pts` : "—"}
                      </td>
                      <td>
                        <input
                          type="number"
                          min={0}
                          className="inline-num"
                          value={draft.markup}
                          onChange={(e) =>
                            setInstDrafts((prev) => ({
                              ...prev,
                              [inst.symbol]: {
                                ...draft,
                                markup: e.target.value,
                              },
                            }))
                          }
                        />
                      </td>
                      <td>
                        <input
                          type="text"
                          className="inline-num"
                          value={draft.maxLot}
                          onChange={(e) =>
                            setInstDrafts((prev) => ({
                              ...prev,
                              [inst.symbol]: {
                                ...draft,
                                maxLot: e.target.value,
                              },
                            }))
                          }
                        />
                      </td>
                      <td className={inst.trading_enabled ? "ok" : "err"}>
                        {inst.trading_enabled ? "ENABLED" : "DISABLED"}
                      </td>
                      <td>
                        <div className="row">
                          <button
                            type="button"
                            className="btn-sec"
                            disabled={busy}
                            onClick={() => void saveInstrumentConfig(inst.symbol)}
                          >
                            Save
                          </button>
                          <button
                            type="button"
                            className="btn-sec"
                            disabled={busy}
                            onClick={() => void toggleSymbol(inst)}
                          >
                            {inst.trading_enabled ? "Disable" : "Enable"}
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {tab === "audit" && (
        <section className="card">
          <div className="card-head">
            <h2>Compliance & Risk Audit Log</h2>
            <div className="row wrap">
              <input
                className="filter-input"
                placeholder="Search action, target, or details..."
                value={auditSearch}
                onChange={(e) => setAuditSearch(e.target.value)}
              />
              <select
                className="filter-select"
                value={auditActionFilter}
                onChange={(e) => setAuditActionFilter(e.target.value)}
              >
                {auditActions.map((act) => (
                  <option key={act} value={act}>
                    {act}
                  </option>
                ))}
              </select>
              <button
                type="button"
                className="btn-sec"
                onClick={exportAuditCsv}
              >
                Export CSV
              </button>
            </div>
          </div>

          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>ID</th>
                  <th>Action</th>
                  <th>Target</th>
                  <th>Details</th>
                  <th>Time (UTC)</th>
                </tr>
              </thead>
              <tbody>
                {filteredAudit.slice(0, 100).map((a) => (
                  <tr key={a.id}>
                    <td className="mono">{a.id}</td>
                    <td>
                      <span className="audit-badge">{a.action}</span>
                    </td>
                    <td>
                      {a.target_type} {a.target_id ?? ""}
                    </td>
                    <td className="mono muted" style={{ fontSize: 11 }}>
                      {JSON.stringify(a.details_json)}
                    </td>
                    <td className="muted mono">{a.created_at}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </div>
  );
}

export default App;
