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
      onQuoteBatch: (quotes: unknown[]) => void;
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

    if (this.browserWs) {
      this.browserWs.close();
      this.browserWs = null;
    }

    const wsBase = this.apiBase.replace(/^http/, "ws");
    const seqParam =
      callbacks.lastSeq && callbacks.lastSeq > 0
        ? `&last_seq=${callbacks.lastSeq}`
        : "";
    const ws = new WebSocket(
      `${wsBase}/api/v1/ws?token=${encodeURIComponent(this.accessToken)}${seqParam}`
    );
    this.browserWs = ws;

    let pendingQuotes: Record<string, unknown> = {};
    const flushTimer = window.setInterval(() => {
      const vals = Object.values(pendingQuotes);
      if (vals.length > 0) {
        pendingQuotes = {};
        callbacks.onQuoteBatch(vals);
      }
    }, 50);

    ws.onopen = () => {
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
      try {
        const env = JSON.parse(ev.data) as WsEnvelope;
        if (env.type === "quote.updated") {
          const q = env.data as { symbol?: string };
          if (q?.symbol) {
            pendingQuotes[q.symbol] = q;
          }
        } else {
          callbacks.onEnvelope(env);
        }
      } catch {
        // Ignore malformed frame
      }
    };

    ws.onclose = () => {
      window.clearInterval(flushTimer);
      callbacks.onStatus(false, "WebSocket disconnected");
    };
  }

  stopStream(): void {
    if (this.browserWs) {
      this.browserWs.close();
      this.browserWs = null;
    }
  }
}

export const apiClient = new ApiClient();
