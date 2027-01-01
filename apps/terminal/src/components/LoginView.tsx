import { useState, type FormEvent } from "react";
import { useTerminalStore } from "../store/useTerminalStore";

export function LoginView() {
  const { apiBase, setApiBase, login, verify2fa, challengeToken } =
    useTerminalStore();
  const [email, setEmail] = useState("trader@demo.forexpro.local");
  const [password, setPassword] = useState("DemoTrader#2026");
  const [totpCode, setTotpCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const handleLogin = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      await login(email, password);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Login failed");
    } finally {
      setLoading(false);
    }
  };

  const handle2fa = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      await verify2fa(totpCode);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Invalid 2FA code");
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="login-shell">
      <div className="login-card">
        <div className="demo-pill">DEMO ENVIRONMENT ONLY — NO REAL FUNDS</div>
        <h1>ForexPro Terminal</h1>
        <p className="muted">
          API-first desktop trading terminal connected to Simulator LP
        </p>

        {!challengeToken ? (
          <form onSubmit={handleLogin} className="stack">
            <label>
              <span>API Server URL</span>
              <input
                type="url"
                value={apiBase}
                onChange={(e) => setApiBase(e.target.value)}
                required
              />
            </label>
            <label>
              <span>Email</span>
              <input
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                required
              />
            </label>
            <label>
              <span>Password</span>
              <input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
              />
            </label>
            {error && <div className="error-box">{error}</div>}
            <button type="submit" className="btn-primary" disabled={loading}>
              {loading ? "Signing in..." : "Sign In to Demo Terminal"}
            </button>
          </form>
        ) : (
          <form onSubmit={handle2fa} className="stack">
            <label>
              <span>Authenticator 2FA Code (6 digits)</span>
              <input
                type="text"
                inputMode="numeric"
                maxLength={6}
                placeholder="123456"
                value={totpCode}
                onChange={(e) => setTotpCode(e.target.value)}
                required
              />
            </label>
            {error && <div className="error-box">{error}</div>}
            <button type="submit" className="btn-primary" disabled={loading}>
              {loading ? "Verifying..." : "Verify 2FA"}
            </button>
          </form>
        )}

        <div className="demo-creds">
          <strong>Seeded Demo Accounts:</strong>
          <div>Trader: trader@demo.forexpro.local / DemoTrader#2026</div>
          <div>2FA Trader: trader2fa@demo.forexpro.local (TOTP: JBSWY3DPEHPK3PXP)</div>
        </div>
      </div>
    </div>
  );
}
