import { Component, lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { useShallow } from "zustand/react/shallow";
import { LoginView } from "./components/LoginView";
import { useTerminalStore } from "./store/useTerminalStore";

interface ErrorBoundaryState {
  error: Error | null;
}

class WorkspaceErrorBoundary extends Component<
  { children: ReactNode; onLogout: () => void },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="login-shell">
          <div className="login-card stack">
            <div className="demo-pill">WORKSPACE RECOVERY</div>
            <h2>Terminal Render Error</h2>
            <div className="error-box">{this.state.error.message}</div>
            <div className="row-gap">
              <button
                type="button"
                className="btn-primary"
                onClick={() => this.setState({ error: null })}
              >
                Retry Workspace
              </button>
              <button
                type="button"
                className="chip"
                onClick={() => {
                  this.setState({ error: null });
                  this.props.onLogout();
                }}
              >
                Back to Login
              </button>
            </div>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

const MarketWatch = lazy(() =>
  import("./components/MarketWatch").then((m) => ({ default: m.MarketWatch }))
);
const TradingChart = lazy(() =>
  import("./components/TradingChart").then((m) => ({ default: m.TradingChart }))
);
const OrderTicket = lazy(() =>
  import("./components/OrderTicket").then((m) => ({ default: m.OrderTicket }))
);
const PositionsPanel = lazy(() =>
  import("./components/PositionsPanel").then((m) => ({
    default: m.PositionsPanel,
  }))
);
const SessionsModal = lazy(() =>
  import("./components/SessionsModal").then((m) => ({
    default: m.SessionsModal,
  }))
);
const SymbolSearchModal = lazy(() =>
  import("./components/SymbolSearchModal").then((m) => ({
    default: m.SymbolSearchModal,
  }))
);

export function App() {
  const {
    accessToken,
    profile,
    account,
    wsState,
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
      wsState: s.wsState,
      loadingSession: s.loadingSession,
      sessionError: s.sessionError,
      compactLayout: s.compactLayout,
      toggleCompactLayout: s.toggleCompactLayout,
      logout: s.logout,
    }))
  );
  const [showSessions, setShowSessions] = useState(false);
  const [showSearch, setShowSearch] = useState(false);

  useEffect(() => {
    if (!accessToken || !profile) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowSearch((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [accessToken, profile]);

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
          <button
            type="button"
            className="search-pill"
            onClick={() => setShowSearch(true)}
            title="Quick symbol search (Ctrl+K)"
          >
            Search (Ctrl+K)
          </button>
          <span
            className={`ws-dot ${
              wsState === "live"
                ? "online"
                : wsState === "connecting" || wsState === "reconnecting"
                ? "pending"
                : "offline"
            }`}
          >
            {wsState === "live"
              ? "LIVE STREAM"
              : wsState === "connecting"
              ? "CONNECTING..."
              : wsState === "reconnecting"
              ? "RECONNECTING..."
              : "DISCONNECTED"}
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

      <WorkspaceErrorBoundary onLogout={() => void logout()}>
        <Suspense
          fallback={
            <div className="muted center" style={{ padding: 24 }}>
              Loading trading workspace...
            </div>
          }
        >
          <main className="workspace-grid">
            <MarketWatch />
            <TradingChart />
            <OrderTicket />
            <PositionsPanel />
          </main>

          {showSessions && (
            <SessionsModal onClose={() => setShowSessions(false)} />
          )}
          {showSearch && (
            <SymbolSearchModal onClose={() => setShowSearch(false)} />
          )}
        </Suspense>
      </WorkspaceErrorBoundary>
    </div>
  );
}

export default App;
