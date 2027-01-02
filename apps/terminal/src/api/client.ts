import { Channel, invoke } from "@tauri-apps/api/core";
import type { WsEnvelope } from "../types/api";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

const RENDER_DEFAULT_API = "https://forex-trading-terminal.onrender.com";

export function defaultApiBase(): string {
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

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

export class ApiClient {
  private apiBase = defaultApiBase();
  private accessToken: string | null = null;
  private browserWs: WebSocket | null = null;
  private streamStopRequested = false;
  private reconnectTimer: number | null = null;
  private reconnectAttempt = 0;
  private streamGeneration = 0;

  async configure(apiBase: string, accessToken: string | null): Promise<void> {
    this.apiBase = apiBase.replace(/\/+$/, "");
    this.accessToken = accessToken;
    if (isTauriRuntime()) {
      await invoke("set_session_credentials", {
        apiBase: this.apiBase,
        accessToken: this.accessToken,
      });
    }
  }

  async request<T>(
    method: string,
    path: string,
    body?: unknown,
    idempotencyKey?: string
  ): Promise<T> {
    if (isTauriRuntime()) {
      return await invoke<T>("api_request", {
        method,
        path,
        body: body ?? null,
        idempotencyKey: idempotencyKey ?? null,
      });
    }

    const headers: Record<string, string> = {};
    if (body !== undefined) {
      headers["Content-Type"] = "application/json";
    }
    if (this.accessToken) {
      headers["Authorization"] = `Bearer ${this.accessToken}`;
    }
    if (idempotencyKey) {
      headers["Idempotency-Key"] = idempotencyKey;
    }

    let res: Response;
    try {
      res = await fetch(`${this.apiBase}/api/v1${path}`, {
        method,
        headers,
        body: body !== undefined ? JSON.stringify(body) : undefined,
      });
    } catch {
      throw new Error(
        `Cannot reach backend API at ${this.apiBase}. Start the Rust server with "pnpm dev:server" (requires Rust & Cargo installed).`
      );
    }

    const text = await res.text();
    let parsed: Record<string, unknown> & { error?: { message?: string } } = {};
    if (text.trim()) {
      try {
        parsed = JSON.parse(text) as Record<string, unknown> & {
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
      const msg = parsed?.error?.message ?? `HTTP ${res.status}`;
      throw new Error(msg);
    }
    return parsed as T;
  }

  async startStream(
    symbols: string[],
    callbacks: {
      lastSeq?: number;
      getLastSeq?: () => number;
      refreshAuth?: () => Promise<string | null>;
      onQuoteBatch: (quotes: unknown[], maxSeq?: number) => void;
      onEnvelope: (env: WsEnvelope) => void;
      onStatus: (connected: boolean, message: string) => void;
    }
  ): Promise<void> {
    if (!this.accessToken) {
      throw new Error("Cannot start stream without access token");
    }

    if (isTauriRuntime()) {
      const channel = new Channel<
        | { kind: "quote_batch"; quotes: unknown[] }
        | { kind: "event"; envelope: WsEnvelope }
        | { kind: "status"; connected: boolean; message: string }
      >();
      channel.onmessage = (msg) => {
        if (msg.kind === "quote_batch") {
          callbacks.onQuoteBatch(msg.quotes);
        } else if (msg.kind === "event") {
          callbacks.onEnvelope(msg.envelope);
        } else if (msg.kind === "status") {
          callbacks.onStatus(msg.connected, msg.message);
        }
      };
      await invoke("start_quote_stream", {
        symbols,
        lastSeq: callbacks.lastSeq ?? null,
        onEvent: channel,
      });
      return;
    }

    this.stopStream();
    this.streamStopRequested = false;
    this.reconnectAttempt = 0;
    const gen = ++this.streamGeneration;

    const connectBrowserWs = async () => {
      if (this.streamStopRequested || gen !== this.streamGeneration) return;

      if (this.reconnectAttempt > 0 && callbacks.refreshAuth) {
        try {
          const freshToken = await callbacks.refreshAuth();
          if (freshToken) {
            this.accessToken = freshToken;
          }
        } catch {
          // Keep current token; reconnect loop will handle server response
        }
      }

      if (
        this.streamStopRequested ||
        gen !== this.streamGeneration ||
        !this.accessToken
      ) {
        return;
      }

      const wsBase = this.apiBase.replace(/^http/, "ws");
      const seqVal = callbacks.getLastSeq
        ? callbacks.getLastSeq()
        : callbacks.lastSeq ?? 0;
      const seqParam = seqVal > 0 ? `&last_seq=${seqVal}` : "";
      const ws = new WebSocket(
        `${wsBase}/api/v1/ws?token=${encodeURIComponent(this.accessToken)}${seqParam}`
      );
      this.browserWs = ws;

      let pendingQuotes: Record<string, unknown> = {};
      let pendingMaxSeq = 0;
      const flushTimer = window.setInterval(() => {
        const vals = Object.values(pendingQuotes);
        if (vals.length > 0) {
          const seqSnap = pendingMaxSeq > 0 ? pendingMaxSeq : undefined;
          pendingQuotes = {};
          pendingMaxSeq = 0;
          callbacks.onQuoteBatch(vals, seqSnap);
        }
      }, 50);

      const pingTimer = window.setInterval(() => {
        if (ws.readyState === WebSocket.OPEN) {
          ws.send(
            JSON.stringify({ op: "ping", ts: new Date().toISOString() })
          );
        }
      }, 25_000);

      const cleanupTimers = () => {
        window.clearInterval(flushTimer);
        window.clearInterval(pingTimer);
      };

      ws.onopen = () => {
        if (this.browserWs !== ws || this.streamStopRequested) {
          cleanupTimers();
          ws.close();
          return;
        }
        this.reconnectAttempt = 0;
        callbacks.onStatus(true, "Connected");
        ws.send(
          JSON.stringify({
            op: "subscribe",
            symbols,
            max_rate_ms: 50,
          })
        );
      };

      ws.onmessage = (ev) => {
        if (this.browserWs !== ws) return;
        try {
          const env = JSON.parse(ev.data) as WsEnvelope;
          if (env.type === "quote.updated") {
            const q = env.data as { symbol?: string };
            if (q?.symbol) {
              pendingQuotes[q.symbol] = q;
            }
            if (typeof env.seq === "number" && env.seq > pendingMaxSeq) {
              pendingMaxSeq = env.seq;
            }
          } else {
            callbacks.onEnvelope(env);
          }
        } catch {
          // Ignore malformed frame
        }
      };

      ws.onerror = () => {
        // Browser emits onclose right after onerror; reconnect runs in onclose
      };

      ws.onclose = () => {
        cleanupTimers();
        if (this.browserWs !== ws) return;
        this.browserWs = null;
        if (this.streamStopRequested || gen !== this.streamGeneration) {
          callbacks.onStatus(false, "WebSocket disconnected");
          return;
        }
        this.reconnectAttempt += 1;
        const delayMs = Math.min(
          10_000,
          1000 * Math.pow(2, Math.min(this.reconnectAttempt - 1, 3))
        );
        callbacks.onStatus(
          false,
          `WebSocket disconnected — reconnecting in ${Math.round(delayMs / 1000)}s...`
        );
        this.reconnectTimer = window.setTimeout(() => {
          this.reconnectTimer = null;
          void connectBrowserWs();
        }, delayMs);
      };
    };

    void connectBrowserWs();
  }

  stopStream(): void {
    this.streamStopRequested = true;
    this.streamGeneration += 1;
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.browserWs) {
      const sock = this.browserWs;
      this.browserWs = null;
      sock.close();
    }
  }
}

export const apiClient = new ApiClient();
