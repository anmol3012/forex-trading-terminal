import { useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { LoginView } from "./components/LoginView";
import { MarketWatch } from "./components/MarketWatch";
import { OrderTicket } from "./components/OrderTicket";
import { PositionsPanel } from "./components/PositionsPanel";
import { SessionsModal } from "./components/SessionsModal";
import { TradingChart } from "./components/TradingChart";
import { useTerminalStore } from "./store/useTerminalStore";

export function App() {
  const {
    accessToken,
    profile,
    account,
    wsConnected,
    loadingSession,
    sessionError,
    compactLayout,
    toggleCompactLayout,
    logout,
  } = useTerminalStore(
    useShallow((s) => ({
      accessToken: s.accessToken,
      profile: s.profile,
      account: s.account,
      wsConnected: s.wsConnected,
      loadingSession: s.loadingSession,
      sessionError: s.sessionError,
      compactLayout: s.compactLayout,
      toggleCompactLayout: s.toggleCompactLayout,
      logout: s.logout,
    }))
  );
  const [showSessions, setShowSessions] = useState(false);

  if (!accessToken || !profile) {
    return <LoginView />;
  }

  if (loadingSession) {
    return (
      <div className="login-shell">
        <div className="login-card center">
          <div className="demo-pill">DEMO ENVIRONMENT</div>
          <h2>Loading Trading Session...</h2>
          <p className="muted">Syncing instruments, quotes, orders, and positions</p>
        </div>
      </div>
    );
  }

  return (
    <div className={`app-shell ${compactLayout ? "compact" : ""}`}>
      <header className="top-bar">
        <div className="row-gap">
          <span className="demo-badge">DEMO ENVIRONMENT — NO REAL MONEY</span>
          <strong>ForexPro Terminal</strong>
          <span className={`ws-dot ${wsConnected ? "online" : "offline"}`}>
            {wsConnected ? "LIVE STREAM" : "DISCONNECTED"}
          </span>
        </div>

        {account && (
          <div className="account-strip">
            <span>
              Balance: <strong>${account.balance}</strong>
            </span>
            <span>
              Equity: <strong>${account.equity}</strong>
            </span>
            <span>
              Margin: <strong>${account.margin_used}</strong>
            </span>
            <span>
              Free: <strong>${account.free_margin}</strong>
            </span>
            <span>
              Level: <strong>{account.margin_level_pct}%</strong>
            </span>
          </div>
        )}

        <div className="row-gap">
          <button
            type="button"
            className="chip"
            onClick={toggleCompactLayout}
          >
            {compactLayout ? "Standard Layout" : "Compact Layout"}
          </button>
          <button
            type="button"
            className="chip"
            onClick={() => setShowSessions(true)}
          >
            Sessions
          </button>
          <button type="button" className="chip" onClick={() => void logout()}>
            Logout ({profile.email})
          </button>
        </div>
      </header>

      {sessionError && (
        <div className="error-box" style={{ padding: "6px 14px" }}>
          {sessionError}
        </div>
      )}

      <main className="workspace-grid">
        <MarketWatch />
        <TradingChart />
        <OrderTicket />
        <PositionsPanel />
      </main>

      {showSessions && (
        <SessionsModal onClose={() => setShowSessions(false)} />
      )}
    </div>
  );
}

export default App;
