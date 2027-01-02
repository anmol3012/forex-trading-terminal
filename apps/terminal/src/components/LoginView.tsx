import { useEffect, useRef, useState, type FormEvent } from "react";
import { isTauriRuntime } from "../api/client";
import { useTerminalStore } from "../store/useTerminalStore";

interface GoogleAccountsIdApi {
  initialize: (cfg: {
    client_id: string;
    callback: (resp: { credential?: string }) => void;
  }) => void;
  renderButton: (
    parent: HTMLElement,
    options: { theme?: string; size?: string; width?: number; text?: string }
  ) => void;
}

declare global {
  interface Window {
    google?: {
      accounts?: {
        id?: GoogleAccountsIdApi;
      };
    };
  }
}

export function LoginView() {
  const {
    apiBase,
    setApiBase,
    login,
    register,
    loginWithGoogle,
    fetchAuthConfig,
    verify2fa,
    challengeToken,
  } = useTerminalStore();

  const [mode, setMode] = useState<"signin" | "signup">("signin");
  const [email, setEmail] = useState("trader@demo.forexpro.local");
  const [password, setPassword] = useState("DemoTrader#2026");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [totpCode, setTotpCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const envClientId =
    (import.meta as { env?: Record<string, string | undefined> }).env
      ?.VITE_GOOGLE_CLIENT_ID?.trim() || null;
  const [googleClientId, setGoogleClientId] = useState<string | null>(
    envClientId
  );
  const googleBtnRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void fetchAuthConfig()
        .then((cfg) => {
          if (!cancelled) {
            setGoogleClientId(cfg.google_client_id || envClientId);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setGoogleClientId(envClientId);
          }
        });
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [apiBase, envClientId, fetchAuthConfig]);

  useEffect(() => {
    if (!googleClientId || isTauriRuntime() || challengeToken) return;
    let cancelled = false;

    const renderGoogleButton = () => {
      if (cancelled || !googleBtnRef.current) return;
      const gsi = window.google?.accounts?.id;
      if (!gsi) return;
      googleBtnRef.current.innerHTML = "";
      gsi.initialize({
        client_id: googleClientId,
        callback: (resp) => {
          if (!resp.credential) {
            setError("Google Sign-In did not return a credential");
            return;
          }
          setError(null);
          setLoading(true);
          void loginWithGoogle(resp.credential)
            .catch((err) => {
              setError(
                err instanceof Error ? err.message : "Google sign-in failed"
              );
            })
            .finally(() => setLoading(false));
        },
      });
      gsi.renderButton(googleBtnRef.current, {
        theme: "filled_black",
        size: "large",
        width: 372,
        text: "continue_with",
      });
    };

    if (window.google?.accounts?.id) {
      renderGoogleButton();
      return () => {
        cancelled = true;
      };
    }

    const existingScript = document.querySelector<HTMLScriptElement>(
      'script[data-forexpro-gsi="true"]'
    );
    if (existingScript) {
      existingScript.addEventListener("load", renderGoogleButton);
      return () => {
        cancelled = true;
        existingScript.removeEventListener("load", renderGoogleButton);
      };
    }

    const script = document.createElement("script");
    script.src = "https://accounts.google.com/gsi/client";
    script.async = true;
    script.defer = true;
    script.dataset.forexproGsi = "true";
    script.addEventListener("load", renderGoogleButton);
    document.head.appendChild(script);

    return () => {
      cancelled = true;
      script.removeEventListener("load", renderGoogleButton);
    };
  }, [googleClientId, challengeToken, mode, loginWithGoogle]);

  const switchMode = (next: "signin" | "signup") => {
    setMode(next);
    setError(null);
    if (next === "signup") {
      if (email === "trader@demo.forexpro.local") {
        setEmail("");
        setPassword("");
      }
      setConfirmPassword("");
    } else if (!email) {
      setEmail("trader@demo.forexpro.local");
      setPassword("DemoTrader#2026");
    }
  };

  const handleAuthSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);

    if (mode === "signup") {
      if (password.length < 8) {
        setError("Password must be at least 8 characters");
        return;
      }
      if (password !== confirmPassword) {
        setError("Passwords do not match");
        return;
      }
    }

    setLoading(true);
    try {
      if (mode === "signup") {
        await register(email, password);
      } else {
        await login(email, password);
      }
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : mode === "signup"
          ? "Sign up failed"
          : "Login failed"
      );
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
          <>
            <div className="auth-tabs" role="tablist">
              <button
                type="button"
                className={`auth-tab ${mode === "signin" ? "active" : ""}`}
                onClick={() => switchMode("signin")}
              >
                Sign In
              </button>
              <button
                type="button"
                className={`auth-tab ${mode === "signup" ? "active" : ""}`}
                onClick={() => switchMode("signup")}
              >
                Sign Up ($100k Demo)
              </button>
            </div>

            <form onSubmit={handleAuthSubmit} className="stack">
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
                  placeholder="you@example.com"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  required
                />
              </label>
              <label>
                <span>Password</span>
                <input
                  type="password"
                  placeholder={
                    mode === "signup" ? "At least 8 characters" : ""
                  }
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  required
                />
              </label>
              {mode === "signup" && (
                <label>
                  <span>Confirm Password</span>
                  <input
                    type="password"
                    placeholder="Re-enter password"
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    required
                  />
                </label>
              )}
              {error && <div className="error-box">{error}</div>}
              <button type="submit" className="btn-primary" disabled={loading}>
                {loading
                  ? mode === "signup"
                    ? "Creating Demo Account..."
                    : "Signing in..."
                  : mode === "signup"
                  ? "Create $100,000 Demo Account"
                  : "Sign In to Demo Terminal"}
              </button>
            </form>

            <div className="auth-divider">
              <span>or</span>
            </div>

            {isTauriRuntime() ? (
              <div className="google-hint muted">
                Google browser sign-in is available on the web terminal; use email Sign In or Sign Up here.
              </div>
            ) : googleClientId ? (
              <div ref={googleBtnRef} className="google-btn-slot" />
            ) : (
              <button
                type="button"
                className="btn-google-disabled"
                onClick={() =>
                  setError(
                    "Google Sign-In is ready—set GOOGLE_CLIENT_ID on the backend server (Render) to enable the Google popup."
                  )
                }
              >
                <span className="google-g">G</span>
                <span>Continue with Google (needs GOOGLE_CLIENT_ID)</span>
              </button>
            )}
          </>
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
