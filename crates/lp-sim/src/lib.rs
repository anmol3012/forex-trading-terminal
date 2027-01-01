use chrono::Utc;
use forexpro_domain::{OrderType, RawQuote, Side, Symbol};
use forexpro_lp_core::{ClOrdId, LiquidityProvider, LpError, LpEvent, LpOrder};
use rand::Rng;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, RwLock};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct SimulatorConfig {
    pub lp_id: String,
    pub quote_interval_ms: u64,
    pub connect_latency_ms: u64,
    pub fill_delay_ms: u64,
    pub partial_fill_ratio: Option<Decimal>,
    pub reject_next_order: bool,
    pub timeout_next_order: bool,
    pub unresolved_timeout_next_order: bool,
    pub force_disconnect: bool,
}

impl Default for SimulatorConfig {
    fn default() -> Self {
        Self {
            lp_id: "lp-sim-1".to_string(),
            quote_interval_ms: 150,
            connect_latency_ms: 0,
            fill_delay_ms: 25,
            partial_fill_ratio: None,
            reject_next_order: false,
            timeout_next_order: false,
            unresolved_timeout_next_order: false,
            force_disconnect: false,
        }
    }
}

#[derive(Debug, Clone)]
struct SimOrderRecord {
    order: LpOrder,
    filled: bool,
    cancelled: bool,
    rejected: bool,
    unresolved: bool,
    fill_price: Option<Decimal>,
}

pub struct SimulatorLp {
    config: RwLock<SimulatorConfig>,
    lp_id: String,
    connected: Arc<AtomicBool>,
    subscribed: Arc<RwLock<HashSet<Symbol>>>,
    quotes: Arc<RwLock<HashMap<Symbol, RawQuote>>>,
    orders: Arc<RwLock<HashMap<ClOrdId, SimOrderRecord>>>,
    tx: broadcast::Sender<LpEvent>,
    ticker_started: AtomicBool,
}

impl SimulatorLp {
    pub fn new(config: SimulatorConfig) -> Self {
        let (tx, _rx) = broadcast::channel(4096);
        let mut initial_quotes = HashMap::new();
        let now = Utc::now();

        let defaults = [
            ("EURUSD", dec!(1.08450), dec!(1.08456)),
            ("GBPUSD", dec!(1.26720), dec!(1.26730)),
            ("USDJPY", dec!(153.420), dec!(153.432)),
            ("USDCHF", dec!(0.88410), dec!(0.88422)),
            ("AUDUSD", dec!(0.65420), dec!(0.65430)),
            ("XAUUSD", dec!(2645.20), dec!(2645.70)),
        ];

        for (sym_str, bid, ask) in defaults {
            if let Ok(sym) = Symbol::new(sym_str) {
                initial_quotes.insert(
                    sym.clone(),
                    RawQuote {
                        symbol: sym,
                        lp_id: config.lp_id.clone(),
                        bid,
                        ask,
                        ts: now,
                    },
                );
            }
        }

        let lp_id = config.lp_id.clone();
        Self {
            config: RwLock::new(config),
            lp_id,
            connected: Arc::new(AtomicBool::new(false)),
            subscribed: Arc::new(RwLock::new(HashSet::new())),
            quotes: Arc::new(RwLock::new(initial_quotes)),
            orders: Arc::new(RwLock::new(HashMap::new())),
            tx,
            ticker_started: AtomicBool::new(false),
        }
    }

    pub async fn set_reject_next_order(&self, reject: bool) {
        let mut cfg = self.config.write().await;
        cfg.reject_next_order = reject;
    }

    pub async fn set_timeout_next_order(&self, timeout: bool) {
        let mut cfg = self.config.write().await;
        cfg.timeout_next_order = timeout;
    }

    pub async fn set_unresolved_timeout_next_order(&self, unresolved: bool) {
        let mut cfg = self.config.write().await;
        cfg.unresolved_timeout_next_order = unresolved;
    }

    pub async fn resolve_unresolved_order(&self, id: &ClOrdId, fill_price: Option<Decimal>) {
        if let Some(rec) = self.orders.write().await.get_mut(id) {
            rec.unresolved = false;
            rec.filled = true;
            if rec.fill_price.is_none() {
                rec.fill_price = fill_price;
            }
        }
    }

    pub async fn set_force_disconnect(&self, force: bool) {
        let mut cfg = self.config.write().await;
        cfg.force_disconnect = force;
    }

    pub async fn set_fill_delay_ms(&self, delay_ms: u64) {
        let mut cfg = self.config.write().await;
        cfg.fill_delay_ms = delay_ms;
    }

    pub async fn set_partial_fill_ratio(&self, ratio: Option<Decimal>) {
        let mut cfg = self.config.write().await;
        cfg.partial_fill_ratio = ratio;
    }

    pub async fn set_connected(&self, connected: bool, reason: &str) {
        self.connected.store(connected, Ordering::SeqCst);
        if connected {
            let _ = self.tx.send(LpEvent::Connected {
                lp_id: self.lp_id.clone(),
            });
        } else {
            let _ = self.tx.send(LpEvent::Disconnected {
                lp_id: self.lp_id.clone(),
                reason: reason.to_string(),
            });
        }
    }

    pub async fn latest_quote(&self, symbol: &Symbol) -> Option<RawQuote> {
        self.quotes.read().await.get(symbol).cloned()
    }

    fn spawn_quote_loop(&self) {
        if self.ticker_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let connected = Arc::clone(&self.connected);
        let subscribed = Arc::clone(&self.subscribed);
        let quotes = Arc::clone(&self.quotes);
        let tx = self.tx.clone();
        let interval_ms = self
            .config
            .try_read()
            .map(|c| c.quote_interval_ms)
            .unwrap_or(150);

        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(interval_ms.max(25)));
            loop {
                ticker.tick().await;
                if !connected.load(Ordering::SeqCst) {
                    continue;
                }
                let syms: Vec<Symbol> = subscribed.read().await.iter().cloned().collect();
                if syms.is_empty() {
                    continue;
                }
                let now = Utc::now();
                let mut guard = quotes.write().await;
                let mut rng = rand::thread_rng();

                for sym in syms {
                    if let Some(q) = guard.get_mut(&sym) {
                        let step = match sym.as_str() {
                            "USDJPY" => dec!(0.004),
                            "XAUUSD" => dec!(0.15),
                            _ => dec!(0.00003),
                        };
                        let dir: i32 = rng.gen_range(-2..=2);
                        let delta = step * Decimal::from(dir);
                        let spread = q.ask - q.bid;
                        let next_bid = (q.bid + delta).max(step);
                        let next_ask = next_bid + spread;
                        q.bid = next_bid;
                        q.ask = next_ask;
                        q.ts = now;
                        let _ = tx.send(LpEvent::Quote(q.clone()));
                    }
                }
            }
        });
    }

    fn fill_price_for_order(order: &LpOrder, quote: &RawQuote) -> Decimal {
        match order.side {
            Side::Buy => quote.ask,
            Side::Sell => quote.bid,
        }
    }

    fn should_trigger_pending(order: &LpOrder, quote: &RawQuote) -> bool {
        let market_px = Self::fill_price_for_order(order, quote);
        match (order.order_type, order.side) {
            (OrderType::Market, _) => true,
            (OrderType::Limit, Side::Buy) => order.limit_price.is_some_and(|lp| market_px <= lp),
            (OrderType::Limit, Side::Sell) => order.limit_price.is_some_and(|lp| market_px >= lp),
            (OrderType::Stop, Side::Buy) => order.stop_price.is_some_and(|sp| market_px >= sp),
            (OrderType::Stop, Side::Sell) => order.stop_price.is_some_and(|sp| market_px <= sp),
            (OrderType::StopLimit, Side::Buy) => {
                order.stop_price.is_some_and(|sp| market_px >= sp)
                    && order.limit_price.is_some_and(|lp| market_px <= lp)
            }
            (OrderType::StopLimit, Side::Sell) => {
                order.stop_price.is_some_and(|sp| market_px <= sp)
                    && order.limit_price.is_some_and(|lp| market_px >= lp)
            }
        }
    }
}

#[async_trait::async_trait]
impl LiquidityProvider for SimulatorLp {
    fn id(&self) -> &str {
        &self.lp_id
    }

    async fn connect(&self) -> Result<(), LpError> {
        let (force_disconnect, connect_latency_ms) = {
            let cfg = self.config.read().await;
            (cfg.force_disconnect, cfg.connect_latency_ms)
        };
        if connect_latency_ms > 0 {
            tokio::time::sleep(Duration::from_millis(connect_latency_ms)).await;
        }
        if force_disconnect {
            return Err(LpError::Disconnected(self.lp_id.clone()));
        }
        self.connected.store(true, Ordering::SeqCst);
        let _ = self.tx.send(LpEvent::Connected {
            lp_id: self.lp_id.clone(),
        });
        self.spawn_quote_loop();
        Ok(())
    }

    async fn subscribe(&self, symbols: &[Symbol]) -> Result<(), LpError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(LpError::Disconnected(self.lp_id.clone()));
        }
        let mut sub = self.subscribed.write().await;
        let quotes_guard = self.quotes.read().await;
        for sym in symbols {
            if !quotes_guard.contains_key(sym) {
                return Err(LpError::SubscriptionFailed {
                    lp_id: self.lp_id.clone(),
                    reason: format!("unsupported symbol {}", sym),
                });
            }
            sub.insert(sym.clone());
        }
        Ok(())
    }

    async fn send_order(&self, order: &LpOrder) -> Result<(), LpError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(LpError::Disconnected(self.lp_id.clone()));
        }

        let quote = self
            .quotes
            .read()
            .await
            .get(&order.symbol)
            .cloned()
            .ok_or_else(|| LpError::OrderSubmitFailed {
                lp_id: self.lp_id.clone(),
                reason: format!("no quote available for {}", order.symbol),
            })?;

        let (fill_delay_ms, reject_once, timeout_once, unresolved_once, partial_ratio) = {
            let mut cfg = self.config.write().await;
            let reject = cfg.reject_next_order;
            let timeout = cfg.timeout_next_order;
            let unresolved = cfg.unresolved_timeout_next_order;
            cfg.reject_next_order = false;
            cfg.timeout_next_order = false;
            cfg.unresolved_timeout_next_order = false;
            (
                cfg.fill_delay_ms,
                reject,
                timeout,
                unresolved,
                cfg.partial_fill_ratio,
            )
        };

        let fill_px_immediate = Self::fill_price_for_order(order, &quote);
        self.orders.write().await.insert(
            order.cl_ord_id.clone(),
            SimOrderRecord {
                order: order.clone(),
                filled: timeout_once && !unresolved_once,
                cancelled: false,
                rejected: false,
                unresolved: unresolved_once,
                fill_price: if timeout_once || unresolved_once {
                    Some(fill_px_immediate)
                } else {
                    None
                },
            },
        );

        if timeout_once || unresolved_once {
            // Simulate response timeout; caller must query order_status instead of resending.
            return Err(LpError::Timeout {
                lp_id: self.lp_id.clone(),
            });
        }

        let tx = self.tx.clone();
        let lp_id = self.lp_id.clone();
        let cl_ord_id = order.cl_ord_id.clone();
        let order_clone = order.clone();
        let orders_map = Arc::clone(&self.orders);
        let quotes_map = Arc::clone(&self.quotes);

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(fill_delay_ms)).await;
            let now = Utc::now();

            if reject_once {
                if let Some(rec) = orders_map.write().await.get_mut(&cl_ord_id) {
                    rec.rejected = true;
                }
                let _ = tx.send(LpEvent::OrderRejected {
                    lp_id,
                    cl_ord_id,
                    reason: "simulated LP liquidity reject".to_string(),
                    ts: now,
                });
                return;
            }

            let _ = tx.send(LpEvent::OrderAccepted {
                lp_id: lp_id.clone(),
                cl_ord_id: cl_ord_id.clone(),
                lp_order_id: format!("sim_{}", Uuid::new_v4()),
                ts: now,
            });

            // For pending Limit/Stop orders, poll quote until trigger or cancel.
            if order_clone.order_type != OrderType::Market {
                loop {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let is_cancelled = orders_map
                        .read()
                        .await
                        .get(&cl_ord_id)
                        .is_none_or(|r| r.cancelled);
                    if is_cancelled {
                        return;
                    }
                    if let Some(latest_q) =
                        quotes_map.read().await.get(&order_clone.symbol).cloned()
                    {
                        if Self::should_trigger_pending(&order_clone, &latest_q) {
                            break;
                        }
                    }
                }
            }

            let latest_q = quotes_map
                .read()
                .await
                .get(&order_clone.symbol)
                .cloned()
                .unwrap_or(quote);
            let fill_px = Self::fill_price_for_order(&order_clone, &latest_q);

            if let Some(ratio) = partial_ratio {
                if ratio > Decimal::ZERO && ratio < Decimal::ONE {
                    let first_vol = (order_clone.volume * ratio).round_dp(2).max(dec!(0.01));
                    if first_vol < order_clone.volume {
                        let rem_vol = order_clone.volume - first_vol;
                        let _ = tx.send(LpEvent::OrderPartiallyFilled {
                            lp_id: lp_id.clone(),
                            cl_ord_id: cl_ord_id.clone(),
                            lp_exec_id: format!("ex_{}", Uuid::new_v4()),
                            fill_volume: first_vol,
                            fill_price: fill_px,
                            leaves_volume: rem_vol,
                            ts: Utc::now(),
                        });
                        tokio::time::sleep(Duration::from_millis(fill_delay_ms.max(10))).await;
                        if let Some(rec) = orders_map.write().await.get_mut(&cl_ord_id) {
                            rec.filled = true;
                            rec.fill_price = Some(fill_px);
                        }
                        let _ = tx.send(LpEvent::OrderFilled {
                            lp_id,
                            cl_ord_id,
                            lp_exec_id: format!("ex_{}", Uuid::new_v4()),
                            fill_volume: rem_vol,
                            fill_price: fill_px,
                            ts: Utc::now(),
                        });
                        return;
                    }
                }
            }

            if let Some(rec) = orders_map.write().await.get_mut(&cl_ord_id) {
                rec.filled = true;
                rec.fill_price = Some(fill_px);
            }
            let _ = tx.send(LpEvent::OrderFilled {
                lp_id,
                cl_ord_id,
                lp_exec_id: format!("ex_{}", Uuid::new_v4()),
                fill_volume: order_clone.volume,
                fill_price: fill_px,
                ts: Utc::now(),
            });
        });

        Ok(())
    }

    async fn cancel_order(&self, id: &ClOrdId) -> Result<(), LpError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(LpError::Disconnected(self.lp_id.clone()));
        }
        let mut guard = self.orders.write().await;
        let rec = guard.get_mut(id).ok_or_else(|| LpError::OrderNotFound {
            lp_id: self.lp_id.clone(),
            cl_ord_id: id.to_string(),
        })?;
        if rec.filled || rec.rejected {
            return Err(LpError::OrderSubmitFailed {
                lp_id: self.lp_id.clone(),
                reason: "order already finalized".to_string(),
            });
        }
        rec.cancelled = true;
        let _ = self.tx.send(LpEvent::OrderCancelled {
            lp_id: self.lp_id.clone(),
            cl_ord_id: id.clone(),
            ts: Utc::now(),
        });
        Ok(())
    }

    async fn order_status(&self, id: &ClOrdId) -> Result<(), LpError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(LpError::Disconnected(self.lp_id.clone()));
        }
        let rec =
            self.orders
                .read()
                .await
                .get(id)
                .cloned()
                .ok_or_else(|| LpError::OrderNotFound {
                    lp_id: self.lp_id.clone(),
                    cl_ord_id: id.to_string(),
                })?;
        let now = Utc::now();
        if rec.unresolved {
            let _ = self.tx.send(LpEvent::OrderStatusUnknown {
                lp_id: self.lp_id.clone(),
                cl_ord_id: id.clone(),
                reason: "LP execution status pending upstream confirmation".to_string(),
                ts: now,
            });
        } else if rec.filled {
            if let Some(px) = rec.fill_price {
                let _ = self.tx.send(LpEvent::OrderFilled {
                    lp_id: self.lp_id.clone(),
                    cl_ord_id: id.clone(),
                    lp_exec_id: format!("status_{}", Uuid::new_v4()),
                    fill_volume: rec.order.volume,
                    fill_price: px,
                    ts: now,
                });
            }
        } else if rec.cancelled {
            let _ = self.tx.send(LpEvent::OrderCancelled {
                lp_id: self.lp_id.clone(),
                cl_ord_id: id.clone(),
                ts: now,
            });
        } else if rec.rejected {
            let _ = self.tx.send(LpEvent::OrderRejected {
                lp_id: self.lp_id.clone(),
                cl_ord_id: id.clone(),
                reason: "rejected".to_string(),
                ts: now,
            });
        } else {
            let _ = self.tx.send(LpEvent::OrderAccepted {
                lp_id: self.lp_id.clone(),
                cl_ord_id: id.clone(),
                lp_order_id: format!("sim_status_{}", id),
                ts: now,
            });
        }
        Ok(())
    }

    fn events(&self) -> broadcast::Receiver<LpEvent> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forexpro_domain::TimeInForce;

    #[tokio::test]
    async fn simulator_streams_quotes_and_fills_market_order(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let lp = SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 30,
            fill_delay_ms: 10,
            ..Default::default()
        });
        let mut rx = lp.events();
        lp.connect().await?;
        let syms = vec![
            Symbol::new("EURUSD")?,
            Symbol::new("GBPUSD")?,
            Symbol::new("USDJPY")?,
        ];
        lp.subscribe(&syms).await?;

        lp.send_order(&LpOrder {
            cl_ord_id: ClOrdId::new("cl_1"),
            symbol: Symbol::new("EURUSD")?,
            side: Side::Buy,
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Gtc,
            volume: dec!(0.10),
            limit_price: None,
            stop_price: None,
            max_slippage_points: Some(10),
        })
        .await?;

        let mut saw_fill = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
                if let LpEvent::OrderFilled { cl_ord_id, .. } = ev {
                    if cl_ord_id.as_str() == "cl_1" {
                        saw_fill = true;
                        break;
                    }
                }
            }
        }
        assert!(saw_fill);
        Ok(())
    }

    #[tokio::test]
    async fn simulator_supports_partial_fill_and_reject() -> Result<(), Box<dyn std::error::Error>>
    {
        let lp = SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 100,
            fill_delay_ms: 10,
            partial_fill_ratio: Some(dec!(0.5)),
            ..Default::default()
        });
        let mut rx = lp.events();
        lp.connect().await?;
        lp.subscribe(&[Symbol::new("EURUSD")?]).await?;

        lp.send_order(&LpOrder {
            cl_ord_id: ClOrdId::new("cl_partial"),
            symbol: Symbol::new("EURUSD")?,
            side: Side::Sell,
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Gtc,
            volume: dec!(0.20),
            limit_price: None,
            stop_price: None,
            max_slippage_points: None,
        })
        .await?;

        let mut saw_partial = false;
        let mut saw_final = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && !(saw_partial && saw_final) {
            if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
                match ev {
                    LpEvent::OrderPartiallyFilled { fill_volume, .. } => {
                        assert_eq!(fill_volume, dec!(0.10));
                        saw_partial = true;
                    }
                    LpEvent::OrderFilled { fill_volume, .. } => {
                        assert_eq!(fill_volume, dec!(0.10));
                        saw_final = true;
                    }
                    _ => {}
                }
            }
        }
        assert!(saw_partial && saw_final);

        lp.set_reject_next_order(true).await;
        lp.send_order(&LpOrder {
            cl_ord_id: ClOrdId::new("cl_rej"),
            symbol: Symbol::new("EURUSD")?,
            side: Side::Buy,
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Gtc,
            volume: dec!(0.10),
            limit_price: None,
            stop_price: None,
            max_slippage_points: None,
        })
        .await?;

        let mut saw_reject = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
                if let LpEvent::OrderRejected { cl_ord_id, .. } = ev {
                    if cl_ord_id.as_str() == "cl_rej" {
                        saw_reject = true;
                        break;
                    }
                }
            }
        }
        assert!(saw_reject);
        Ok(())
    }

    #[tokio::test]
    async fn simulator_handles_disconnect_timeout_status_and_nonblocking_streaming(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 1) Connection failure when force_disconnect is true
        let failing = SimulatorLp::new(SimulatorConfig {
            force_disconnect: true,
            ..Default::default()
        });
        assert!(matches!(
            failing.connect().await,
            Err(LpError::Disconnected(_))
        ));

        // 2) Streaming EURUSD, GBPUSD, USDJPY + timeout -> order_status recovery
        let lp = SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 25,
            connect_latency_ms: 10,
            fill_delay_ms: 10,
            ..Default::default()
        });
        let mut rx = lp.events();
        lp.connect().await?;
        lp.subscribe(&[
            Symbol::new("EURUSD")?,
            Symbol::new("GBPUSD")?,
            Symbol::new("USDJPY")?,
        ])
        .await?;

        let mut seen_syms = HashSet::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && seen_syms.len() < 3 {
            if let Ok(Ok(LpEvent::Quote(q))) =
                tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                assert!(q.ask > q.bid);
                seen_syms.insert(q.symbol.as_str().to_string());
            }
        }
        assert_eq!(seen_syms.len(), 3);

        // Simulate timeout on send_order, then resolve via order_status
        lp.set_timeout_next_order(true).await;
        let cl_id = ClOrdId::new("cl_timeout_1");
        let send_res = lp
            .send_order(&LpOrder {
                cl_ord_id: cl_id.clone(),
                symbol: Symbol::new("GBPUSD")?,
                side: Side::Buy,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.10),
                limit_price: None,
                stop_price: None,
                max_slippage_points: None,
            })
            .await;
        assert!(matches!(send_res, Err(LpError::Timeout { .. })));

        lp.order_status(&cl_id).await?;
        let mut resolved = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(LpEvent::OrderFilled { cl_ord_id, .. })) =
                tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                if cl_ord_id == cl_id {
                    resolved = true;
                    break;
                }
            }
        }
        assert!(resolved);

        // Disconnection blocks new orders cleanly
        lp.set_connected(false, "simulated network drop").await;
        let after_disc = lp
            .send_order(&LpOrder {
                cl_ord_id: ClOrdId::new("cl_while_down"),
                symbol: Symbol::new("USDJPY")?,
                side: Side::Sell,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.10),
                limit_price: None,
                stop_price: None,
                max_slippage_points: None,
            })
            .await;
        assert!(matches!(after_disc, Err(LpError::Disconnected(_))));
        Ok(())
    }
}
