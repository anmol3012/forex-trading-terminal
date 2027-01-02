import { create } from "zustand";
import { apiClient, defaultApiBase, isTauriRuntime } from "../api/client";
import type {
  AccountSummary,
  AuthConfigResponse,
  AuthTokensResponse,
  Candle,
  Execution,
  Instrument,
  LoginResponse,
  Order,
  OrderPreviewResponse,
  PlaceOrderRequest,
  Position,
  Quote,
  SessionInfo,
  Timeframe,
  UserProfile,
  WsEnvelope,
} from "../types/api";

export interface AlertItem {
  id: string;
  level: "info" | "success" | "warn" | "error";
  message: string;
  ts: string;
}

interface TerminalState {
  apiBase: string;
  accessToken: string | null;
  refreshToken: string | null;
  challengeToken: string | null;
  profile: UserProfile | null;
  wsConnected: boolean;
  wsState: "connecting" | "live" | "reconnecting" | "offline";
  lastSeq: number;
  loadingSession: boolean;
  sessionError: string | null;
  candlesLoading: boolean;
  candlesError: string | null;

  instruments: Record<string, Instrument>;
  quotes: Record<string, Quote>;
  prevBid: Record<string, string>;
  favourites: string[];
  selectedSymbol: string;
  selectedTimeframe: Timeframe;
  candles: Candle[];
  candleCache: Record<string, Candle[]>;

  orders: Order[];
  positions: Position[];
  executions: Execution[];
  account: AccountSummary | null;
  sessions: SessionInfo[];
  alerts: AlertItem[];
  compactLayout: boolean;

  setApiBase: (url: string) => void;
  setSelectedSymbol: (symbol: string) => void;
  setSelectedTimeframe: (tf: Timeframe) => void;
  toggleFavourite: (symbol: string) => void;
  toggleCompactLayout: () => void;
  pushAlert: (level: AlertItem["level"], message: string) => void;

  login: (email: string, password: string) => Promise<LoginResponse>;
  register: (email: string, password: string) => Promise<AuthTokensResponse>;
  loginWithGoogle: (idToken: string) => Promise<AuthTokensResponse>;
  fetchAuthConfig: () => Promise<AuthConfigResponse>;
  verify2fa: (code: string) => Promise<void>;
  logout: () => Promise<void>;
  bootstrapSession: () => Promise<void>;
  fetchCandles: (symbol?: string, tf?: Timeframe) => Promise<void>;
  previewOrder: (req: {
    symbol: string;
    side: "buy" | "sell";
    type: string;
    volume: string;
    price?: string | null;
  }) => Promise<OrderPreviewResponse>;
  placeOrder: (req: PlaceOrderRequest) => Promise<void>;
  cancelOrder: (orderId: string) => Promise<void>;
  modifyPosition: (
    id: string,
    stopLoss: string | null,
    takeProfit: string | null
  ) => Promise<void>;
  closePosition: (id: string, volume?: string) => Promise<void>;
  closeAllPositions: () => Promise<void>;
  fetchSessions: () => Promise<void>;
  revokeSession: (id: string) => Promise<void>;
}

const savedFavs = (() => {
  try {
    const raw = localStorage.getItem("forexpro.favourites");
    return raw ? (JSON.parse(raw) as string[]) : ["EURUSD", "GBPUSD", "USDJPY"];
  } catch {
    return ["EURUSD", "GBPUSD", "USDJPY"];
  }
})();

export const useTerminalStore = create<TerminalState>((set, get) => ({
  apiBase: defaultApiBase(),
  accessToken: null,
  refreshToken: null,
  challengeToken: null,
  profile: null,
  wsConnected: false,
  wsState: "offline",
  lastSeq: 0,
  loadingSession: false,
  sessionError: null,
  candlesLoading: false,
  candlesError: null,

  instruments: {},
  quotes: {},
  prevBid: {},
  favourites: savedFavs,
  selectedSymbol: "EURUSD",
  selectedTimeframe: "M1",
  candles: [],
  candleCache: {},

  orders: [],
  positions: [],
  executions: [],
  account: null,
  sessions: [],
  alerts: [],
  compactLayout: false,

  setApiBase: (url) => set({ apiBase: url }),

  setSelectedSymbol: (symbol) => {
    set({ selectedSymbol: symbol });
    void get().fetchCandles(symbol, get().selectedTimeframe);
  },

  setSelectedTimeframe: (tf) => {
    set({ selectedTimeframe: tf });
    void get().fetchCandles(get().selectedSymbol, tf);
  },

  toggleFavourite: (symbol) => {
    const cur = get().favourites;
    const next = cur.includes(symbol)
      ? cur.filter((s) => s !== symbol)
      : [...cur, symbol];
    try {
      localStorage.setItem("forexpro.favourites", JSON.stringify(next));
    } catch {
      // ignore storage errors
    }
    set({ favourites: next });
  },

  toggleCompactLayout: () =>
    set((s) => ({ compactLayout: !s.compactLayout })),

  pushAlert: (level, message) =>
    set((s) => ({
      alerts: [
        {
          id: `${Date.now()}-${Math.random()}`,
          level,
          message,
          ts: new Date().toISOString(),
        },
        ...s.alerts,
      ].slice(0, 30),
    })),

  login: async (email, password) => {
    await apiClient.configure(get().apiBase, null);
    const resp = await apiClient.request<LoginResponse>("POST", "/auth/login", {
      email,
      password,
      device_name: isTauriRuntime() ? "ForexPro Desktop" : "ForexPro Web",
      platform: isTauriRuntime() ? "desktop" : "web",
    });

    if (resp.requires_2fa) {
      set({ challengeToken: resp.challenge_token });
      return resp;
    }

    if (resp.access_token) {
      set({
        accessToken: resp.access_token,
        refreshToken: resp.refresh_token,
        challengeToken: null,
      });
      await apiClient.configure(get().apiBase, resp.access_token);
      await get().bootstrapSession();
    }
    return resp;
  },

  register: async (email, password) => {
    await apiClient.configure(get().apiBase, null);
    const resp = await apiClient.request<AuthTokensResponse>(
      "POST",
      "/auth/register",
      {
        email,
        password,
        device_name: isTauriRuntime() ? "ForexPro Desktop" : "ForexPro Web",
        platform: isTauriRuntime() ? "desktop" : "web",
      }
    );
    set({
      accessToken: resp.access_token,
      refreshToken: resp.refresh_token,
      challengeToken: null,
    });
    await apiClient.configure(get().apiBase, resp.access_token);
    await get().bootstrapSession();
    return resp;
  },

  loginWithGoogle: async (idToken) => {
    await apiClient.configure(get().apiBase, null);
    const resp = await apiClient.request<AuthTokensResponse>(
      "POST",
      "/auth/google",
      {
        id_token: idToken,
        device_name: isTauriRuntime() ? "ForexPro Desktop" : "ForexPro Web",
        platform: isTauriRuntime() ? "desktop" : "web",
      }
    );
    set({
      accessToken: resp.access_token,
      refreshToken: resp.refresh_token,
      challengeToken: null,
    });
    await apiClient.configure(get().apiBase, resp.access_token);
    await get().bootstrapSession();
    return resp;
  },

  fetchAuthConfig: async () => {
    await apiClient.configure(get().apiBase, null);
    return await apiClient.request<AuthConfigResponse>("GET", "/auth/config");
  },

  verify2fa: async (code) => {
    const challenge = get().challengeToken;
    if (!challenge) {
      throw new Error("Missing 2FA challenge");
    }
    const resp = await apiClient.request<AuthTokensResponse>(
      "POST",
      "/auth/2fa",
      { challenge_token: challenge, code }
    );
    set({
      accessToken: resp.access_token,
      refreshToken: resp.refresh_token,
      challengeToken: null,
    });
    await apiClient.configure(get().apiBase, resp.access_token);
    await get().bootstrapSession();
  },

  logout: async () => {
    try {
      await apiClient.request("POST", "/auth/logout", {
        refresh_token: get().refreshToken,
      });
    } catch {
      // ignore if already expired
    }
    apiClient.stopStream();
    await apiClient.configure(get().apiBase, null);
    set({
      accessToken: null,
      refreshToken: null,
      profile: null,
      wsConnected: false,
      wsState: "offline",
      lastSeq: 0,
      orders: [],
      positions: [],
      executions: [],
      account: null,
      alerts: [],
      candles: [],
      candleCache: {},
    });
  },

  bootstrapSession: async () => {
    set({ loadingSession: true, sessionError: null });
    try {
      const [profile, insts, quotes, orders, positions, account, history] =
        await Promise.all([
          apiClient.request<UserProfile>("GET", "/me"),
          apiClient.request<Instrument[]>("GET", "/instruments"),
          apiClient.request<Quote[]>("GET", "/quotes"),
          apiClient.request<Order[]>("GET", "/orders"),
          apiClient.request<Position[]>("GET", "/positions"),
          apiClient.request<AccountSummary>("GET", "/account"),
          apiClient.request<Execution[]>("GET", "/history"),
        ]);

      const instMap: Record<string, Instrument> = {};
      for (const i of insts) instMap[i.symbol] = i;

      const quoteMap: Record<string, Quote> = {};
      for (const q of quotes) quoteMap[q.symbol] = q;

      set({
        profile,
        instruments: instMap,
        quotes: quoteMap,
        orders,
        positions,
        account,
        executions: history,
        wsState: "connecting",
        loadingSession: false,
      });

      void get().fetchCandles(get().selectedSymbol, get().selectedTimeframe);

      await apiClient.startStream(
        insts.map((i) => i.symbol),
        {
          lastSeq: get().lastSeq > 0 ? get().lastSeq : undefined,
          getLastSeq: () => get().lastSeq,
          refreshAuth: async () => {
            const rt = get().refreshToken;
            if (!rt) return null;
            const refreshed = await apiClient.request<AuthTokensResponse>(
              "POST",
              "/auth/refresh",
              { refresh_token: rt }
            );
            set({
              accessToken: refreshed.access_token,
              refreshToken: refreshed.refresh_token,
            });
            await apiClient.configure(get().apiBase, refreshed.access_token);
            return refreshed.access_token;
          },
          onQuoteBatch: (batch, maxSeq) => {
            const incoming = batch as Quote[];
            set((state) => {
              let changed = false;
              const nextQuotes = { ...state.quotes };
              const nextPrev = { ...state.prevBid };
              for (const q of incoming) {
                const existing = nextQuotes[q.symbol];
                if (
                  existing &&
                  existing.bid === q.bid &&
                  existing.ask === q.ask &&
                  existing.stale === q.stale &&
                  existing.ts === q.ts
                ) {
                  continue;
                }
                if (existing) {
                  nextPrev[q.symbol] = existing.bid;
                }
                nextQuotes[q.symbol] = q;
                changed = true;
              }
              const nextSeq =
                maxSeq && maxSeq > state.lastSeq ? maxSeq : state.lastSeq;
              if (!changed && nextSeq === state.lastSeq) return state;
              // Position P&L & equity arrive strictly from server WS position.updated / account.updated frames
              return {
                quotes: changed ? nextQuotes : state.quotes,
                prevBid: changed ? nextPrev : state.prevBid,
                lastSeq: nextSeq,
              };
            });
          },
        onEnvelope: (env: WsEnvelope) => {
          set({ lastSeq: env.seq });
          if (env.type === "order.updated") {
            const ord = env.data as Order;
            set((state) => {
              const exists = state.orders.some((o) => o.id === ord.id);
              const orders = exists
                ? state.orders.map((o) => (o.id === ord.id ? ord : o))
                : [ord, ...state.orders];
              return { orders };
            });
            if (ord.status === "filled") {
              get().pushAlert(
                "success",
                `Order filled: ${ord.side.toUpperCase()} ${ord.volume} ${ord.symbol} @ ${ord.avg_fill_price ?? "-"}`
              );
              void apiClient
                .request<Execution[]>("GET", "/history")
                .then((executions) => set({ executions }))
                .catch(() => {});
            } else if (ord.status === "rejected") {
              get().pushAlert(
                "error",
                `Order rejected (${ord.symbol}): ${ord.reject_reason ?? "rejected"}`
              );
            }
          } else if (env.type === "position.updated") {
            const pos = env.data as Position;
            set((state) => {
              if (pos.status === "closed") {
                return {
                  positions: state.positions.filter((p) => p.id !== pos.id),
                };
              }
              const exists = state.positions.some((p) => p.id === pos.id);
              const positions = exists
                ? state.positions.map((p) => (p.id === pos.id ? pos : p))
                : [pos, ...state.positions];
              return { positions };
            });
          } else if (env.type === "account.updated") {
            const acc = env.data as AccountSummary;
            set({ account: acc });
            const lvl = Number(acc.margin_level_pct);
            if (Number(acc.margin_used) > 0 && lvl > 0 && lvl <= 100) {
              get().pushAlert(
                "warn",
                `Margin Call Warning: Margin level ${acc.margin_level_pct}%`
              );
            }
          } else if (env.type === "snapshot") {
            const snap = env.data as {
              quotes?: Quote[];
              orders?: Order[];
              positions?: Position[];
              account?: AccountSummary;
            };
            if (snap.quotes) {
              const qm: Record<string, Quote> = {};
              for (const q of snap.quotes) qm[q.symbol] = q;
              set({ quotes: qm });
            }
            if (snap.orders) set({ orders: snap.orders });
            if (snap.positions) set({ positions: snap.positions });
            if (snap.account) set({ account: snap.account });
          }
        },
        onStatus: (connected, message) => {
          set({
            wsConnected: connected,
            wsState: connected
              ? "live"
              : message.includes("reconnecting")
              ? "reconnecting"
              : "offline",
          });
          get().pushAlert(connected ? "info" : "warn", message);
        },
      }
    );
    } catch (err) {
      set({
        loadingSession: false,
        sessionError:
          err instanceof Error ? err.message : "Failed to initialize session",
      });
      throw err;
    }
  },

  fetchCandles: async (symbol, tf) => {
    const sym = symbol ?? get().selectedSymbol;
    const timeframe = tf ?? get().selectedTimeframe;
    const cacheKey = `${sym}:${timeframe}`;
    const cached = get().candleCache[cacheKey];
    if (cached && cached.length > 0) {
      set({ candles: cached, candlesLoading: false, candlesError: null });
    } else {
      set({ candlesLoading: true, candlesError: null });
    }
    try {
      const candles = await apiClient.request<Candle[]>(
        "GET",
        `/candles?symbol=${encodeURIComponent(sym)}&timeframe=${encodeURIComponent(timeframe)}&limit=150`
      );
      set((state) => ({
        candleCache: { ...state.candleCache, [cacheKey]: candles },
        ...(state.selectedSymbol === sym && state.selectedTimeframe === timeframe
          ? { candles, candlesLoading: false }
          : {}),
      }));
    } catch (err) {
      set({
        candlesLoading: false,
        candlesError:
          err instanceof Error ? err.message : "Failed to load chart candles",
      });
    }
  },

  previewOrder: async (req) => {
    return await apiClient.request<OrderPreviewResponse>(
      "POST",
      "/orders/preview",
      req
    );
  },

  placeOrder: async (req) => {
    const idem = crypto.randomUUID();
    await apiClient.request("POST", "/orders", req, idem);
  },

  cancelOrder: async (orderId) => {
    await apiClient.request("DELETE", `/orders/${encodeURIComponent(orderId)}`);
  },

  modifyPosition: async (id, stopLoss, takeProfit) => {
    await apiClient.request("PATCH", `/positions/${encodeURIComponent(id)}`, {
      stop_loss: stopLoss,
      take_profit: takeProfit,
    });
  },

  closePosition: async (id, volume) => {
    await apiClient.request(
      "POST",
      `/positions/${encodeURIComponent(id)}/close`,
      { volume: volume ?? null }
    );
  },

  closeAllPositions: async () => {
    const open = get().positions;
    await Promise.all(open.map((p) => get().closePosition(p.id)));
  },

  fetchSessions: async () => {
    const sessions = await apiClient.request<SessionInfo[]>("GET", "/sessions");
    set({ sessions });
  },

  revokeSession: async (id) => {
    await apiClient.request("DELETE", `/sessions/${encodeURIComponent(id)}`);
    await get().fetchSessions();
  },
}));
