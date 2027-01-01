import { useCallback, useEffect, useState, type FormEvent } from "react";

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

interface Instrument {
  symbol: string;
  markup_points: number;
  max_lot: string;
  trading_enabled: boolean;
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

  const [overview, setOverview] = useState<AdminOverview | null>(null);
  const [instruments, setInstruments] = useState<Instrument[]>([]);
  const [audit, setAudit] = useState<AuditEntry[]>([]);

  const api = useCallback(
    async <T,>(method: string, path: string, body?: unknown): Promise<T> => {
      const headers: Record<string, string> = {};
      if (body !== undefined) headers["Content-Type"] = "application/json";
      if (token) headers["Authorization"] = `Bearer ${token}`;
      let res: Response;
      try {
        res = await fetch(`${apiBase}/api/v1${path}`, {
          method,
          headers,
          body: body !== undefined ? JSON.stringify(body) : undefined,
        });
      } catch {
        throw new Error(
          `Cannot reach backend API at ${apiBase}. Start the Rust server with "pnpm dev:server" (requires Rust & Cargo installed).`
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
      const [ov, inst, logs] = await Promise.all([
        api<AdminOverview>("GET", "/admin/overview"),
        api<Instrument[]>("GET", "/instruments"),
        api<AuditEntry[]>("GET", "/admin/audit-log"),
      ]);
      setOverview(ov);
      setInstruments(inst);
      setAudit(logs);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load admin data");
    }
  }, [api, token]);

  useEffect(() => {
    if (!token) return;
    void refreshAll();
    const id = window.setInterval(() => void refreshAll(), 3000);
    return () => window.clearInterval(id);
  }, [token, refreshAll]);

  const handleLogin = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      let resp: Response;
      try {
        resp = await fetch(`${apiBase}/api/v1/auth/login`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            email,
            password,
            device_name: "Admin Web Console",
            platform: "web",
          }),
        });
      } catch {
        throw new Error(
          `Cannot reach backend API at ${apiBase}. Start the Rust server with "pnpm dev:server" (requires Rust & Cargo installed).`
        );
      }
      const data = await resJson(resp);
      setToken(data.access_token);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Login failed");
    }
  };

  async function resJson(resp: Response) {
    const j = await resp.json();
    if (!resp.ok) throw new Error(j?.error?.message ?? "Auth failed");
    return j;
  }

  const toggleKillSwitch = async () => {
    if (!overview) return;
    setError(null);
    try {
      const next = !overview.global_kill_switch;
      const updated = await api<AdminOverview>("POST", "/admin/kill-switch", {
        enabled: next,
        reason: next ? "Operator emergency halt" : "Operator resumed trading",
      });
      setOverview(updated);
      await refreshAll();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update kill switch");
    }
  };

  const toggleSymbol = async (inst: Instrument) => {
    setError(null);
    try {
      await api("PATCH", `/admin/instruments/${inst.symbol}`, {
        trading_enabled: !inst.trading_enabled,
      });
      await refreshAll();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update symbol");
    }
  };

  if (!token) {
    return (
      <div className="login-wrap">
        <form className="card stack" onSubmit={handleLogin}>
          <span className="demo-tag">DEMO ADMIN CONSOLE</span>
          <h1>ForexPro Risk & Admin</h1>
          <label>
            API Base URL
            <input value={apiBase} onChange={(e) => setApiBase(e.target.value)} />
          </label>
          <label>
            Admin Email
            <input value={email} onChange={(e) => setEmail(e.target.value)} />
          </label>
          <label>
            Password
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </label>
          {error && <div className="err">{error}</div>}
          <button type="submit" className="btn-primary">
            Sign In
          </button>
        </form>
      </div>
    );
  }

  return (
    <div className="admin-shell">
      <header className="top">
        <div className="row">
          <span className="demo-tag">DEMO ENVIRONMENT</span>
          <strong>ForexPro Admin & Risk Console</strong>
        </div>
        <div className="row">
          {overview && (
            <button
              type="button"
              className={overview.global_kill_switch ? "btn-safe" : "btn-kill"}
              onClick={() => void toggleKillSwitch()}
            >
              {overview.global_kill_switch
                ? "KILL SWITCH ACTIVE — CLICK TO RESUME"
                : "ACTIVATE GLOBAL KILL SWITCH"}
            </button>
          )}
          <button type="button" className="btn-sec" onClick={() => setToken(null)}>
            Logout
          </button>
        </div>
      </header>

      {error && <div className="err" style={{ marginBottom: 12 }}>{error}</div>}

      <div className="grid">
        <section className="card">
          <h2>Liquidity Provider Status & Routing</h2>
          <table>
            <thead>
              <tr>
                <th>LP ID</th>
                <th>State</th>
                <th>Fill Ratio</th>
                <th>Avg Latency</th>
                <th>Symbols</th>
              </tr>
            </thead>
            <tbody>
              {overview?.lp_statuses.map((lp) => (
                <tr key={lp.lp_id}>
                  <td>{lp.lp_id}</td>
                  <td className={lp.connected ? "ok" : "err"}>
                    {lp.connected ? "CONNECTED" : "DISCONNECTED"}
                  </td>
                  <td>{lp.fill_ratio_pct}%</td>
                  <td>{lp.avg_latency_ms} ms</td>
                  <td>{lp.active_symbols.join(", ")}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>

        <section className="card">
          <h2>Live Symbol Exposure</h2>
          <table>
            <thead>
              <tr>
                <th>Symbol</th>
                <th>Buy Lots</th>
                <th>Sell Lots</th>
                <th>Net Lots</th>
              </tr>
            </thead>
            <tbody>
              {overview?.symbol_exposure.length ? (
                overview.symbol_exposure.map((e) => (
                  <tr key={e.symbol}>
                    <td>{e.symbol}</td>
                    <td>{e.buy_lots}</td>
                    <td>{e.sell_lots}</td>
                    <td>{e.net_lots}</td>
                  </tr>
                ))
              ) : (
                <tr>
                  <td colSpan={4} className="muted">
                    No open exposure
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </section>

        <section className="card">
          <h2>Instruments & Markup Governance</h2>
          <table>
            <thead>
              <tr>
                <th>Symbol</th>
                <th>Markup (pts)</th>
                <th>Max Lot</th>
                <th>Trading</th>
                <th>Action</th>
              </tr>
            </thead>
            <tbody>
              {instruments.map((inst) => (
                <tr key={inst.symbol}>
                  <td>{inst.symbol}</td>
                  <td>{inst.markup_points}</td>
                  <td>{inst.max_lot}</td>
                  <td className={inst.trading_enabled ? "ok" : "err"}>
                    {inst.trading_enabled ? "ENABLED" : "DISABLED"}
                  </td>
                  <td>
                    <button
                      type="button"
                      className="btn-sec"
                      onClick={() => void toggleSymbol(inst)}
                    >
                      {inst.trading_enabled ? "Disable" : "Enable"}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>

        <section className="card">
          <h2>Audit Log</h2>
          <table>
            <thead>
              <tr>
                <th>ID</th>
                <th>Action</th>
                <th>Target</th>
                <th>Time (UTC)</th>
              </tr>
            </thead>
            <tbody>
              {audit.slice(0, 20).map((a) => (
                <tr key={a.id}>
                  <td>{a.id}</td>
                  <td>{a.action}</td>
                  <td>
                    {a.target_type} {a.target_id ?? ""}
                  </td>
                  <td className="muted">{a.created_at}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
    </div>
  );
}

export default App;
