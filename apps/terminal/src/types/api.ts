export type Side = "buy" | "sell";
export type OrderType = "market" | "limit" | "stop" | "stop_limit";
export type TimeInForce = "gtc" | "ioc" | "fok" | "day";
export type Timeframe = "M1" | "M5" | "M15" | "H1" | "H4" | "D1";

export interface ApiErrorBody {
  error: {
    code: string;
    message: string;
    request_id: string;
  };
}

export interface LoginResponse {
  requires_2fa: boolean;
  challenge_token: string | null;
  access_token: string | null;
  refresh_token: string | null;
  expires_in: number | null;
  environment: string;
}

export interface AuthTokensResponse {
  access_token: string;
  refresh_token: string;
  expires_in: number;
  environment: string;
}

export interface AuthConfigResponse {
  registration_enabled: boolean;
  google_enabled: boolean;
  google_client_id: string | null;
  environment: string;
}

export interface UserProfile {
  id: string;
  email: string;
  role: string;
  user_group: string;
  totp_enabled: boolean;
  environment: string;
  account_id: string;
}

export interface SessionInfo {
  id: string;
  device_name: string;
  platform: string;
  last_seen_at: string;
  created_at: string;
  current: boolean;
}

export interface Instrument {
  symbol: string;
  base_currency: string;
  quote_currency: string;
  digits: number;
  pip_size: string;
  contract_size: string;
  min_lot: string;
  max_lot: string;
  lot_step: string;
  markup_points: number;
  swap_long: string;
  swap_short: string;
  trading_enabled: boolean;
}

export interface Quote {
  symbol: string;
  bid: string;
  ask: string;
  spread_points: number;
  high_24h: string;
  low_24h: string;
  stale: boolean;
  ts: string;
}

export interface Candle {
  symbol: string;
  timeframe: string;
  open_time: string;
  open: string;
  high: string;
  low: string;
  close: string;
  volume: number;
}

export interface OrderPreviewResponse {
  symbol: string;
  estimated_price: string;
  required_margin: string;
  free_margin_after: string;
  estimated_commission: string;
  allowed: boolean;
  reject_reason: string | null;
}

export interface PlaceOrderRequest {
  symbol: string;
  side: Side;
  type: OrderType;
  time_in_force: TimeInForce;
  volume: string;
  limit_price?: string | null;
  stop_price?: string | null;
  max_slippage_points?: number | null;
  stop_loss?: string | null;
  take_profit?: string | null;
}

export interface Order {
  id: string;
  client_order_id: string;
  symbol: string;
  side: Side;
  type: OrderType;
  time_in_force: TimeInForce;
  volume: string;
  filled_volume: string;
  limit_price: string | null;
  stop_price: string | null;
  stop_loss: string | null;
  take_profit: string | null;
  avg_fill_price: string | null;
  status: string;
  reject_reason: string | null;
  created_at: string;
  updated_at: string;
}

export interface Position {
  id: string;
  symbol: string;
  side: Side;
  volume: string;
  open_price: string;
  current_price: string;
  stop_loss: string | null;
  take_profit: string | null;
  unrealized_pnl: string;
  realized_pnl: string;
  swap: string;
  status: string;
  opened_at: string;
  closed_at: string | null;
}

export interface AccountSummary {
  account_id: string;
  environment: string;
  currency: string;
  leverage: number;
  balance: string;
  equity: string;
  margin_used: string;
  free_margin: string;
  margin_level_pct: string;
  unrealized_pnl: string;
  status: string;
}

export interface Execution {
  id: string;
  order_id: string;
  symbol: string;
  side: Side;
  volume: string;
  price: string;
  commission: string;
  executed_at: string;
}

export interface StatementResponse {
  account: AccountSummary;
  closed_positions: Position[];
  executions: Execution[];
  generated_at: string;
}

export interface WsEnvelope {
  type: string;
  seq: number;
  ts: string;
  data: unknown;
}
