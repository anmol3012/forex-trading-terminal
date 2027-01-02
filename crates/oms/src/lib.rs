pub mod error;
pub mod router;

pub use error::OmsError;
pub use router::{LpMetrics, SmartOrderRouter};

use chrono::Utc;
use forexpro_aggregator::PriceAggregator;
use forexpro_domain::{
    calculate_commission, calculate_realized_pnl, calculate_required_margin,
    calculate_unrealized_pnl, Account, AccountId, AggregatedQuote, Execution, ExecutionId,
    LedgerEntry, Order, OrderId, OrderStatus, OrderType, Position, PositionId, PositionStatus,
    Side, Symbol, TimeInForce,
};
use forexpro_lp_core::{ClOrdId, LpEvent, LpOrder};
use forexpro_risk::{PreTradeContext, RiskEngine};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum OmsDomainEvent {
    OrderUpdated(Order),
    PositionUpdated(Position),
    AccountUpdated(Account),
    ExecutionCreated(Execution),
    LedgerAppended(LedgerEntry),
}

#[derive(Debug, Clone)]
pub struct SubmitOrderCommand {
    pub account_id: String,
    pub idempotency_key: String,
    pub symbol: Symbol,
    pub side: Side,
    pub order_type: OrderType,
    pub time_in_force: TimeInForce,
    pub volume: Decimal,
    pub limit_price: Option<Decimal>,
    pub stop_price: Option<Decimal>,
    pub stop_loss: Option<Decimal>,
    pub take_profit: Option<Decimal>,
    pub max_slippage_points: Option<i32>,
}

pub struct OrderManagementSystem {
    aggregator: Arc<PriceAggregator>,
    risk: Arc<RiskEngine>,
    router: Arc<SmartOrderRouter>,
    accounts: RwLock<HashMap<AccountId, Account>>,
    orders: RwLock<HashMap<OrderId, Order>>,
    idempotency_index: RwLock<HashMap<(AccountId, String), OrderId>>,
    cl_ord_index: RwLock<HashMap<String, OrderId>>,
    rejected_lps_by_order: RwLock<HashMap<OrderId, Vec<String>>>,
    closing_targets: RwLock<HashMap<OrderId, PositionId>>,
    order_positions: RwLock<HashMap<OrderId, PositionId>>,
    positions: RwLock<HashMap<PositionId, Position>>,
    executions: RwLock<Vec<Execution>>,
    ledger: RwLock<Vec<LedgerEntry>>,
    tx: broadcast::Sender<OmsDomainEvent>,
}

impl OrderManagementSystem {
    pub fn new(
        aggregator: Arc<PriceAggregator>,
        risk: Arc<RiskEngine>,
        router: Arc<SmartOrderRouter>,
        initial_accounts: Vec<Account>,
    ) -> Self {
        let (tx, _rx) = broadcast::channel(4096);
        let mut acc_map = HashMap::new();
        let mut initial_ledger = Vec::new();
        for (idx, acc) in initial_accounts.into_iter().enumerate() {
            initial_ledger.push(LedgerEntry {
                id: (idx as u64) + 1,
                account_id: acc.id.clone(),
                entry_type: "deposit_demo".to_string(),
                amount: acc.balance,
                balance_after: acc.balance,
                reference_id: Some(acc.id.as_str().to_string()),
                description: "Initial DEMO account funding".to_string(),
                created_at: acc.created_at,
            });
            acc_map.insert(acc.id.clone(), acc);
        }

        Self {
            aggregator,
            risk,
            router,
            accounts: RwLock::new(acc_map),
            orders: RwLock::new(HashMap::new()),
            idempotency_index: RwLock::new(HashMap::new()),
            cl_ord_index: RwLock::new(HashMap::new()),
            rejected_lps_by_order: RwLock::new(HashMap::new()),
            closing_targets: RwLock::new(HashMap::new()),
            order_positions: RwLock::new(HashMap::new()),
            positions: RwLock::new(HashMap::new()),
            executions: RwLock::new(Vec::new()),
            ledger: RwLock::new(initial_ledger),
            tx,
        }
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<OmsDomainEvent> {
        self.tx.subscribe()
    }

    pub fn aggregator(&self) -> &Arc<PriceAggregator> {
        &self.aggregator
    }

    pub fn risk(&self) -> &Arc<RiskEngine> {
        &self.risk
    }

    pub fn router(&self) -> &Arc<SmartOrderRouter> {
        &self.router
    }

    pub async fn get_account(&self, account_id: &str) -> Result<Account, OmsError> {
        let key = AccountId(account_id.to_string());
        self.accounts
            .read()
            .await
            .get(&key)
            .cloned()
            .ok_or_else(|| OmsError::NotFound(format!("account {account_id}")))
    }

    pub async fn ensure_account(&self, account: Account) -> bool {
        let initial_balance = account.balance;
        let account_id = account.id.clone();
        let created_at = account.created_at;
        let mut guard = self.accounts.write().await;
        if guard.contains_key(&account_id) {
            return false;
        }
        let mut seeded = account;
        seeded.balance = Decimal::ZERO;
        guard.insert(account_id.clone(), seeded);
        drop(guard);

        self.append_ledger(
            account_id.as_str(),
            "deposit_demo",
            initial_balance,
            Some(account_id.as_str().to_string()),
            "Initial DEMO account funding".to_string(),
            created_at,
        )
        .await;
        true
    }

    pub async fn compute_account_metrics(
        &self,
        account_id: &str,
    ) -> Result<(Account, Decimal, Decimal, Decimal, Decimal), OmsError> {
        let account = self.get_account(account_id).await?;
        let open_positions = self.list_positions(account_id, true).await;
        let mut unrealized = Decimal::ZERO;
        let mut margin_used = Decimal::ZERO;

        for pos in &open_positions {
            if let Some(inst) = self.aggregator.get_instrument(&pos.symbol).await {
                if let Some(q) = self.aggregator.latest_quote(&pos.symbol).await {
                    let mark = match pos.side {
                        Side::Buy => q.bid,
                        Side::Sell => q.ask,
                    };
                    let (base_to_usd, quote_to_usd) =
                        self.aggregator.usd_conversion_rates(&inst, mark).await;
                    if let Ok(pnl) = calculate_unrealized_pnl(
                        pos.side,
                        pos.volume,
                        inst.contract_size,
                        pos.open_price,
                        mark,
                        quote_to_usd,
                    ) {
                        unrealized += pnl;
                    }
                    if let Ok(m) = calculate_required_margin(
                        &inst,
                        pos.volume,
                        pos.open_price,
                        account.leverage,
                        base_to_usd,
                    ) {
                        margin_used += m;
                    }
                }
            }
        }

        let equity = (account.balance + unrealized).round_dp(2);
        let free_margin = (equity - margin_used).round_dp(2);
        let margin_level_pct = if margin_used > Decimal::ZERO {
            ((equity / margin_used) * dec!(100)).round_dp(2)
        } else {
            Decimal::ZERO
        };

        Ok((
            account,
            equity,
            margin_used.round_dp(2),
            free_margin,
            margin_level_pct,
        ))
    }

    pub async fn preview_order(
        &self,
        account_id: &str,
        symbol: &Symbol,
        side: Side,
        order_type: OrderType,
        volume: Decimal,
        requested_price: Option<Decimal>,
    ) -> Result<forexpro_risk::PreTradeCheckOutcome, OmsError> {
        let (account, equity, margin_used, _, _) = self.compute_account_metrics(account_id).await?;
        let inst = self
            .aggregator
            .get_instrument(symbol)
            .await
            .ok_or_else(|| OmsError::NotFound(format!("instrument {symbol}")))?;
        let quote = self.aggregator.latest_quote(symbol).await;
        let open_positions = self.list_positions(account_id, true).await;
        let ref_px = quote
            .as_ref()
            .map(|q| match side {
                Side::Buy => q.ask,
                Side::Sell => q.bid,
            })
            .unwrap_or(Decimal::ONE);
        let (base_to_usd, _) = self.aggregator.usd_conversion_rates(&inst, ref_px).await;

        let outcome = self
            .risk
            .check_preview(&PreTradeContext {
                account: &account,
                instrument: &inst,
                quote: quote.as_ref(),
                open_positions: &open_positions,
                equity,
                margin_used,
                base_to_usd,
                side,
                order_type,
                volume,
                requested_price,
            })
            .await?;
        Ok(outcome)
    }

    fn validate_sl_tp(
        side: Side,
        ref_price: Decimal,
        stop_loss: Option<Decimal>,
        take_profit: Option<Decimal>,
    ) -> Result<(), OmsError> {
        if let Some(sl) = stop_loss {
            if sl <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "stop_loss must be positive".to_string(),
                ));
            }
            let valid = match side {
                Side::Buy => sl < ref_price,
                Side::Sell => sl > ref_price,
            };
            if !valid {
                return Err(OmsError::InvalidRequest(format!(
                    "invalid stop_loss {sl} for {side} around {ref_price}"
                )));
            }
        }
        if let Some(tp) = take_profit {
            if tp <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "take_profit must be positive".to_string(),
                ));
            }
            let valid = match side {
                Side::Buy => tp > ref_price,
                Side::Sell => tp < ref_price,
            };
            if !valid {
                return Err(OmsError::InvalidRequest(format!(
                    "invalid take_profit {tp} for {side} around {ref_price}"
                )));
            }
        }
        Ok(())
    }

    pub async fn submit_order(&self, cmd: SubmitOrderCommand) -> Result<Order, OmsError> {
        if cmd.idempotency_key.trim().is_empty() {
            return Err(OmsError::InvalidRequest(
                "Idempotency-Key header is required".to_string(),
            ));
        }

        let acc_id = AccountId(cmd.account_id.clone());
        // Idempotency guard: never create a duplicate order on retry
        if let Some(existing_id) = self
            .idempotency_index
            .read()
            .await
            .get(&(acc_id.clone(), cmd.idempotency_key.clone()))
            .cloned()
        {
            if let Some(existing) = self.orders.read().await.get(&existing_id).cloned() {
                return Ok(existing);
            }
        }

        let (account, equity, margin_used, _, _) =
            self.compute_account_metrics(&cmd.account_id).await?;
        let inst = self
            .aggregator
            .get_instrument(&cmd.symbol)
            .await
            .ok_or_else(|| OmsError::NotFound(format!("instrument {}", cmd.symbol)))?;
        let quote = self.aggregator.latest_quote(&cmd.symbol).await;
        let open_positions = self.list_positions(&cmd.account_id, true).await;

        let requested_price = match cmd.order_type {
            OrderType::Market => None,
            OrderType::Limit => cmd.limit_price,
            OrderType::Stop => cmd.stop_price,
            OrderType::StopLimit => cmd.limit_price.or(cmd.stop_price),
        };
        let ref_px = requested_price
            .or_else(|| {
                quote.as_ref().map(|q| match cmd.side {
                    Side::Buy => q.ask,
                    Side::Sell => q.bid,
                })
            })
            .unwrap_or(Decimal::ONE);
        let (base_to_usd, _) = self.aggregator.usd_conversion_rates(&inst, ref_px).await;

        Self::validate_sl_tp(cmd.side, ref_px, cmd.stop_loss, cmd.take_profit)?;

        self.risk
            .validate_and_record_order(&PreTradeContext {
                account: &account,
                instrument: &inst,
                quote: quote.as_ref(),
                open_positions: &open_positions,
                equity,
                margin_used,
                base_to_usd,
                side: cmd.side,
                order_type: cmd.order_type,
                volume: cmd.volume,
                requested_price,
            })
            .await?;

        let now = Utc::now();
        let order_id = OrderId::new(format!("ord_{}", Uuid::new_v4().simple()))?;
        let cl_ord_id = format!("cl_{}", Uuid::new_v4().simple());

        let preferred_lp = quote.as_ref().map(|q| match cmd.side {
            Side::Buy => q.best_ask_lp.as_str(),
            Side::Sell => q.best_bid_lp.as_str(),
        });
        let lp = self
            .router
            .select_lp(&[], preferred_lp)
            .await
            .ok_or_else(|| {
                OmsError::Lp(forexpro_lp_core::LpError::Disconnected(
                    "no connected LP".to_string(),
                ))
            })?;

        let mut order = Order {
            id: order_id.clone(),
            account_id: acc_id.clone(),
            idempotency_key: cmd.idempotency_key.clone(),
            client_order_id: cl_ord_id.clone(),
            symbol: cmd.symbol.clone(),
            side: cmd.side,
            order_type: cmd.order_type,
            time_in_force: cmd.time_in_force,
            volume: cmd.volume,
            filled_volume: Decimal::ZERO,
            limit_price: cmd.limit_price,
            stop_price: cmd.stop_price,
            stop_loss: cmd.stop_loss,
            take_profit: cmd.take_profit,
            max_slippage_points: cmd.max_slippage_points,
            avg_fill_price: None,
            status: OrderStatus::Created,
            reject_reason: None,
            lp_id: Some(lp.id().to_string()),
            created_at: now,
            updated_at: now,
        };

        order.transition(OrderStatus::Sent, now)?;

        self.orders
            .write()
            .await
            .insert(order.id.clone(), order.clone());
        self.idempotency_index
            .write()
            .await
            .insert((acc_id, cmd.idempotency_key), order.id.clone());
        self.cl_ord_index
            .write()
            .await
            .insert(cl_ord_id.clone(), order.id.clone());

        tracing::info!(order_id = %order.id, cl_ord_id = %cl_ord_id, lp_id = %lp.id(), "dispatching order to LP");

        let lp_order = LpOrder {
            cl_ord_id: ClOrdId::new(cl_ord_id),
            symbol: order.symbol.clone(),
            side: order.side,
            order_type: order.order_type,
            time_in_force: order.time_in_force,
            volume: order.volume,
            limit_price: order.limit_price,
            stop_price: order.stop_price,
            max_slippage_points: order.max_slippage_points,
        };

        let lp_id_str = lp.id().to_string();
        if let Err(err) = self.router.send_order(&lp_id_str, &lp_order).await {
            // On disconnect/timeout, never resend blindly: mark Unknown and query LP status asynchronously
            tracing::warn!(order_id = %order.id, error = %err, "LP send error; marking order Unknown pending status query");
            let updated = {
                let mut guard = self.orders.write().await;
                if let Some(o) = guard.get_mut(&order.id) {
                    let _ = o.transition(OrderStatus::Unknown, Utc::now());
                    let u = o.clone();
                    let _ = self.tx.send(OmsDomainEvent::OrderUpdated(u.clone()));
                    Some(u)
                } else {
                    None
                }
            };
            let router = Arc::clone(&self.router);
            let cl_id_bg = lp_order.cl_ord_id.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                let _ = router.query_status(&lp_id_str, &cl_id_bg).await;
            });
            if let Some(u) = updated {
                return Ok(u);
            }
        }

        let _ = self.tx.send(OmsDomainEvent::OrderUpdated(order.clone()));
        Ok(order)
    }

    pub async fn query_order_status(
        &self,
        account_id: &str,
        order_id: &str,
    ) -> Result<Order, OmsError> {
        let order = self.get_order(account_id, order_id).await?;
        if let Some(ref lp_id) = order.lp_id {
            let cl_id = ClOrdId::new(order.client_order_id.clone());
            self.router.query_status(lp_id, &cl_id).await?;
        }
        self.get_order(account_id, order_id).await
    }

    pub async fn modify_order(
        &self,
        account_id: &str,
        order_id: &str,
        limit_price: Option<Decimal>,
        stop_price: Option<Decimal>,
        stop_loss: Option<Decimal>,
        take_profit: Option<Decimal>,
    ) -> Result<Order, OmsError> {
        let oid = OrderId(order_id.to_string());
        let mut guard = self.orders.write().await;
        let order = guard
            .get_mut(&oid)
            .filter(|o| o.account_id.as_str() == account_id)
            .ok_or_else(|| OmsError::NotFound(format!("order {order_id}")))?;
        if order.status.is_terminal() {
            return Err(OmsError::Conflict(
                "cannot modify terminal order".to_string(),
            ));
        }
        if let Some(lp) = limit_price {
            if lp <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "limit_price must be positive".to_string(),
                ));
            }
            order.limit_price = Some(lp);
        }
        if let Some(sp) = stop_price {
            if sp <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "stop_price must be positive".to_string(),
                ));
            }
            order.stop_price = Some(sp);
        }
        if let Some(sl) = stop_loss {
            if sl <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "stop_loss must be positive".to_string(),
                ));
            }
            order.stop_loss = Some(sl);
        }
        if let Some(tp) = take_profit {
            if tp <= Decimal::ZERO {
                return Err(OmsError::InvalidRequest(
                    "take_profit must be positive".to_string(),
                ));
            }
            order.take_profit = Some(tp);
        }
        order.updated_at = Utc::now();
        let updated = order.clone();
        let _ = self.tx.send(OmsDomainEvent::OrderUpdated(updated.clone()));
        Ok(updated)
    }

    pub async fn cancel_order(&self, account_id: &str, order_id: &str) -> Result<Order, OmsError> {
        let oid = OrderId(order_id.to_string());
        let (cl_id, lp_id) = {
            let guard = self.orders.read().await;
            let order = guard
                .get(&oid)
                .filter(|o| o.account_id.as_str() == account_id)
                .ok_or_else(|| OmsError::NotFound(format!("order {order_id}")))?;
            if order.status.is_terminal() {
                return Err(OmsError::Conflict(
                    "order already in terminal state".to_string(),
                ));
            }
            (
                ClOrdId::new(order.client_order_id.clone()),
                order.lp_id.clone(),
            )
        };

        if let Some(lp) = lp_id {
            let _ = self.router.cancel_order(&lp, &cl_id).await;
        }

        let mut guard = self.orders.write().await;
        let order = guard
            .get_mut(&oid)
            .ok_or_else(|| OmsError::NotFound(format!("order {order_id}")))?;
        if !order.status.is_terminal() {
            order.transition(OrderStatus::Cancelled, Utc::now())?;
        }
        let updated = order.clone();
        let _ = self.tx.send(OmsDomainEvent::OrderUpdated(updated.clone()));
        Ok(updated)
    }

    pub async fn modify_position(
        &self,
        account_id: &str,
        position_id: &str,
        stop_loss: Option<Decimal>,
        take_profit: Option<Decimal>,
    ) -> Result<Position, OmsError> {
        let pid = PositionId(position_id.to_string());
        let mut guard = self.positions.write().await;
        let pos = guard
            .get_mut(&pid)
            .filter(|p| p.account_id.as_str() == account_id)
            .ok_or_else(|| OmsError::NotFound(format!("position {position_id}")))?;
        if pos.status != PositionStatus::Open {
            return Err(OmsError::Conflict("position already closed".to_string()));
        }
        Self::validate_sl_tp(pos.side, pos.open_price, stop_loss, take_profit)?;
        pos.stop_loss = stop_loss;
        pos.take_profit = take_profit;
        let updated = pos.clone();
        let _ = self
            .tx
            .send(OmsDomainEvent::PositionUpdated(updated.clone()));
        Ok(updated)
    }

    pub async fn close_position(
        &self,
        account_id: &str,
        position_id: &str,
        volume: Option<Decimal>,
    ) -> Result<Order, OmsError> {
        let pid = PositionId(position_id.to_string());
        let pos = self
            .positions
            .read()
            .await
            .get(&pid)
            .filter(|p| p.account_id.as_str() == account_id)
            .cloned()
            .ok_or_else(|| OmsError::NotFound(format!("position {position_id}")))?;

        if pos.status != PositionStatus::Open {
            return Err(OmsError::Conflict("position already closed".to_string()));
        }

        let close_vol = volume.unwrap_or(pos.volume);
        if close_vol <= Decimal::ZERO || close_vol > pos.volume {
            return Err(OmsError::InvalidRequest(
                "close volume must be > 0 and <= open volume".to_string(),
            ));
        }

        let now = Utc::now();
        let order_id = OrderId::new(format!("ord_{}", Uuid::new_v4().simple()))?;
        let cl_ord_id = format!("cl_{}", Uuid::new_v4().simple());
        let lp = self.router.select_lp(&[], None).await.ok_or_else(|| {
            OmsError::Lp(forexpro_lp_core::LpError::Disconnected(
                "no connected LP".to_string(),
            ))
        })?;

        let mut order = Order {
            id: order_id.clone(),
            account_id: AccountId::new(account_id)?,
            idempotency_key: format!("close_{}_{}", position_id, Uuid::new_v4().simple()),
            client_order_id: cl_ord_id.clone(),
            symbol: pos.symbol.clone(),
            side: pos.side.opposite(),
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Ioc,
            volume: close_vol,
            filled_volume: Decimal::ZERO,
            limit_price: None,
            stop_price: None,
            stop_loss: None,
            take_profit: None,
            max_slippage_points: Some(25),
            avg_fill_price: None,
            status: OrderStatus::Created,
            reject_reason: None,
            lp_id: Some(lp.id().to_string()),
            created_at: now,
            updated_at: now,
        };
        order.transition(OrderStatus::Sent, now)?;

        self.orders
            .write()
            .await
            .insert(order.id.clone(), order.clone());
        self.cl_ord_index
            .write()
            .await
            .insert(cl_ord_id.clone(), order.id.clone());
        self.closing_targets
            .write()
            .await
            .insert(order.id.clone(), pos.id.clone());

        let lp_order = LpOrder {
            cl_ord_id: ClOrdId::new(cl_ord_id),
            symbol: order.symbol.clone(),
            side: order.side,
            order_type: order.order_type,
            time_in_force: order.time_in_force,
            volume: close_vol,
            limit_price: None,
            stop_price: None,
            max_slippage_points: order.max_slippage_points,
        };

        self.router.send_order(lp.id(), &lp_order).await?;
        let _ = self.tx.send(OmsDomainEvent::OrderUpdated(order.clone()));
        Ok(order)
    }

    pub async fn process_lp_event(&self, event: LpEvent) {
        match event {
            LpEvent::Connected { lp_id } => {
                self.router.mark_connected(&lp_id, true).await;
            }
            LpEvent::Disconnected { lp_id, .. } => {
                self.router.mark_connected(&lp_id, false).await;
            }
            LpEvent::Quote(raw) => {
                if let Some(agg) = self.aggregator.ingest_quote(raw).await {
                    self.check_stop_loss_take_profit(&agg).await;
                }
            }
            LpEvent::OrderAccepted { cl_ord_id, ts, .. } => {
                if let Some(order_id) = self
                    .cl_ord_index
                    .read()
                    .await
                    .get(cl_ord_id.as_str())
                    .cloned()
                {
                    let mut guard = self.orders.write().await;
                    if let Some(o) = guard.get_mut(&order_id) {
                        if o.transition(OrderStatus::Accepted, ts).is_ok() {
                            let _ = self.tx.send(OmsDomainEvent::OrderUpdated(o.clone()));
                        }
                    }
                }
            }
            LpEvent::OrderPartiallyFilled {
                lp_id,
                cl_ord_id,
                lp_exec_id,
                fill_volume,
                fill_price,
                ts,
                ..
            } => {
                self.router.record_fill(&lp_id, 20).await;
                self.apply_fill(
                    &lp_id,
                    cl_ord_id.as_str(),
                    &lp_exec_id,
                    fill_volume,
                    fill_price,
                    false,
                    ts,
                )
                .await;
            }
            LpEvent::OrderFilled {
                lp_id,
                cl_ord_id,
                lp_exec_id,
                fill_volume,
                fill_price,
                ts,
            } => {
                self.router.record_fill(&lp_id, 20).await;
                self.apply_fill(
                    &lp_id,
                    cl_ord_id.as_str(),
                    &lp_exec_id,
                    fill_volume,
                    fill_price,
                    true,
                    ts,
                )
                .await;
            }
            LpEvent::OrderRejected {
                lp_id,
                cl_ord_id,
                reason,
                ts,
            } => {
                self.router.record_reject(&lp_id).await;
                self.handle_reject(&lp_id, cl_ord_id.as_str(), &reason, ts)
                    .await;
            }
            LpEvent::OrderCancelled { cl_ord_id, ts, .. } => {
                if let Some(order_id) = self
                    .cl_ord_index
                    .read()
                    .await
                    .get(cl_ord_id.as_str())
                    .cloned()
                {
                    let mut guard = self.orders.write().await;
                    if let Some(o) = guard.get_mut(&order_id) {
                        if o.transition(OrderStatus::Cancelled, ts).is_ok() {
                            let _ = self.tx.send(OmsDomainEvent::OrderUpdated(o.clone()));
                        }
                    }
                }
            }
            LpEvent::OrderStatusUnknown { cl_ord_id, ts, .. } => {
                if let Some(order_id) = self
                    .cl_ord_index
                    .read()
                    .await
                    .get(cl_ord_id.as_str())
                    .cloned()
                {
                    let mut guard = self.orders.write().await;
                    if let Some(o) = guard.get_mut(&order_id) {
                        if o.transition(OrderStatus::Unknown, ts).is_ok() {
                            let _ = self.tx.send(OmsDomainEvent::OrderUpdated(o.clone()));
                        }
                    }
                }
            }
        }
    }

    async fn handle_reject(
        &self,
        lp_id: &str,
        cl_ord_id: &str,
        reason: &str,
        ts: chrono::DateTime<Utc>,
    ) {
        let Some(order_id) = self.cl_ord_index.read().await.get(cl_ord_id).cloned() else {
            return;
        };

        // Fail over only after a confirmed reject if another connected LP is available
        let excluded = {
            let mut map = self.rejected_lps_by_order.write().await;
            let entry = map.entry(order_id.clone()).or_default();
            entry.push(lp_id.to_string());
            entry.clone()
        };

        if let Some(next_lp) = self.router.select_lp(&excluded, None).await {
            if let Some(order) = self.orders.read().await.get(&order_id).cloned() {
                let lp_order = LpOrder {
                    cl_ord_id: ClOrdId::new(order.client_order_id.clone()),
                    symbol: order.symbol.clone(),
                    side: order.side,
                    order_type: order.order_type,
                    time_in_force: order.time_in_force,
                    volume: order.volume - order.filled_volume,
                    limit_price: order.limit_price,
                    stop_price: order.stop_price,
                    max_slippage_points: order.max_slippage_points,
                };
                if self
                    .router
                    .send_order(next_lp.id(), &lp_order)
                    .await
                    .is_ok()
                {
                    if let Some(o) = self.orders.write().await.get_mut(&order_id) {
                        o.lp_id = Some(next_lp.id().to_string());
                        o.updated_at = ts;
                    }
                    return;
                }
            }
        }

        let mut guard = self.orders.write().await;
        if let Some(o) = guard.get_mut(&order_id) {
            o.reject_reason = Some(reason.to_string());
            if o.transition(OrderStatus::Rejected, ts).is_ok() {
                let _ = self.tx.send(OmsDomainEvent::OrderUpdated(o.clone()));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn apply_fill(
        &self,
        lp_id: &str,
        cl_ord_id: &str,
        lp_exec_id: &str,
        fill_volume: Decimal,
        fill_price: Decimal,
        is_final: bool,
        ts: chrono::DateTime<Utc>,
    ) {
        let Some(order_id) = self.cl_ord_index.read().await.get(cl_ord_id).cloned() else {
            return;
        };

        let updated_order = {
            let mut guard = self.orders.write().await;
            let Some(o) = guard.get_mut(&order_id) else {
                return;
            };
            let prev_filled = o.filled_volume;
            let new_filled = (prev_filled + fill_volume).min(o.volume);
            let prev_notional = o.avg_fill_price.unwrap_or(Decimal::ZERO) * prev_filled;
            let added_notional = fill_price * fill_volume;
            if new_filled > Decimal::ZERO {
                o.avg_fill_price =
                    Some(((prev_notional + added_notional) / new_filled).round_dp(5));
            }
            o.filled_volume = new_filled;
            let target_status = if is_final || new_filled >= o.volume {
                OrderStatus::Filled
            } else {
                OrderStatus::PartiallyFilled
            };
            let _ = o.transition(target_status, ts);
            o.clone()
        };

        let commission = calculate_commission(fill_volume).unwrap_or(Decimal::ZERO);
        let exec = Execution {
            id: ExecutionId(format!("exec_{}", Uuid::new_v4().simple())),
            order_id: updated_order.id.clone(),
            account_id: updated_order.account_id.clone(),
            lp_id: lp_id.to_string(),
            lp_exec_id: lp_exec_id.to_string(),
            symbol: updated_order.symbol.clone(),
            side: updated_order.side,
            volume: fill_volume,
            price: fill_price,
            commission,
            executed_at: ts,
        };
        self.executions.write().await.push(exec.clone());
        let _ = self.tx.send(OmsDomainEvent::ExecutionCreated(exec));
        let _ = self
            .tx
            .send(OmsDomainEvent::OrderUpdated(updated_order.clone()));

        // Apply commission ledger entry
        self.append_ledger(
            updated_order.account_id.as_str(),
            "commission",
            -commission,
            Some(updated_order.id.as_str().to_string()),
            format!("Commission on {} {}", updated_order.symbol, fill_volume),
            ts,
        )
        .await;

        let closing_target = self
            .closing_targets
            .read()
            .await
            .get(&updated_order.id)
            .cloned();
        if let Some(position_id) = closing_target {
            self.apply_close_fill(&position_id, fill_volume, fill_price, ts)
                .await;
        } else {
            self.open_or_augment_position(&updated_order, fill_volume, fill_price, ts)
                .await;
        }
    }

    async fn open_or_augment_position(
        &self,
        order: &Order,
        fill_volume: Decimal,
        fill_price: Decimal,
        ts: chrono::DateTime<Utc>,
    ) {
        let existing_pos_id = self.order_positions.read().await.get(&order.id).cloned();
        if let Some(pos_id) = existing_pos_id {
            let updated = {
                let mut guard = self.positions.write().await;
                if let Some(pos) = guard.get_mut(&pos_id) {
                    let prev_vol = pos.volume;
                    let new_vol = prev_vol + fill_volume;
                    if new_vol > Decimal::ZERO {
                        let notional = (pos.open_price * prev_vol) + (fill_price * fill_volume);
                        pos.open_price = (notional / new_vol).round_dp(5);
                    }
                    pos.volume = new_vol;
                    Some(pos.clone())
                } else {
                    None
                }
            };
            if let Some(pos) = updated {
                let _ = self.tx.send(OmsDomainEvent::PositionUpdated(pos));
                return;
            }
        }

        let pos = Position {
            id: PositionId(format!("pos_{}", Uuid::new_v4().simple())),
            account_id: order.account_id.clone(),
            symbol: order.symbol.clone(),
            side: order.side,
            volume: fill_volume,
            open_price: fill_price,
            stop_loss: order.stop_loss,
            take_profit: order.take_profit,
            realized_pnl: Decimal::ZERO,
            swap: Decimal::ZERO,
            status: PositionStatus::Open,
            opened_at: ts,
            closed_at: None,
            close_price: None,
        };
        self.order_positions
            .write()
            .await
            .insert(order.id.clone(), pos.id.clone());
        self.positions
            .write()
            .await
            .insert(pos.id.clone(), pos.clone());
        let _ = self.tx.send(OmsDomainEvent::PositionUpdated(pos));
    }

    async fn apply_close_fill(
        &self,
        position_id: &PositionId,
        close_volume: Decimal,
        close_price: Decimal,
        ts: chrono::DateTime<Utc>,
    ) {
        let (account_id, symbol, side, open_price, actual_closed) = {
            let mut guard = self.positions.write().await;
            let Some(pos) = guard.get_mut(position_id) else {
                return;
            };
            let actual_closed = close_volume.min(pos.volume);
            (
                pos.account_id.clone(),
                pos.symbol.clone(),
                pos.side,
                pos.open_price,
                actual_closed,
            )
        };

        let realized = if let Some(inst) = self.aggregator.get_instrument(&symbol).await {
            let (_, quote_to_usd) = self
                .aggregator
                .usd_conversion_rates(&inst, close_price)
                .await;
            calculate_realized_pnl(
                side,
                actual_closed,
                inst.contract_size,
                open_price,
                close_price,
                quote_to_usd,
            )
            .unwrap_or(Decimal::ZERO)
        } else {
            Decimal::ZERO
        };

        let final_pos = {
            let mut guard = self.positions.write().await;
            let Some(pos) = guard.get_mut(position_id) else {
                return;
            };
            pos.realized_pnl += realized;
            pos.volume -= actual_closed;
            if pos.volume <= Decimal::ZERO {
                pos.volume = Decimal::ZERO;
                pos.status = PositionStatus::Closed;
                pos.closed_at = Some(ts);
                pos.close_price = Some(close_price);
            }
            pos.clone()
        };

        let _ = self.tx.send(OmsDomainEvent::PositionUpdated(final_pos));

        self.append_ledger(
            account_id.as_str(),
            "realized_pnl",
            realized,
            Some(position_id.as_str().to_string()),
            format!(
                "Realized P&L closing {} {} @ {}",
                symbol, actual_closed, close_price
            ),
            ts,
        )
        .await;
    }

    async fn append_ledger(
        &self,
        account_id: &str,
        entry_type: &str,
        amount: Decimal,
        reference_id: Option<String>,
        description: String,
        ts: chrono::DateTime<Utc>,
    ) {
        let acc_key = AccountId(account_id.to_string());
        let updated_acc = {
            let mut accounts = self.accounts.write().await;
            let Some(acc) = accounts.get_mut(&acc_key) else {
                return;
            };
            acc.balance = (acc.balance + amount).round_dp(2);
            acc.clone()
        };

        let mut ledger = self.ledger.write().await;
        let next_id = (ledger.len() as u64) + 1;
        let entry = LedgerEntry {
            id: next_id,
            account_id: acc_key,
            entry_type: entry_type.to_string(),
            amount,
            balance_after: updated_acc.balance,
            reference_id,
            description,
            created_at: ts,
        };
        ledger.push(entry.clone());

        let _ = self.tx.send(OmsDomainEvent::LedgerAppended(entry));
        let _ = self.tx.send(OmsDomainEvent::AccountUpdated(updated_acc));
    }

    async fn check_stop_loss_take_profit(&self, quote: &AggregatedQuote) {
        let to_close: Vec<(AccountId, PositionId)> = {
            let guard = self.positions.read().await;
            guard
                .values()
                .filter(|p| p.status == PositionStatus::Open && p.symbol == quote.symbol)
                .filter_map(|p| {
                    let close_px = match p.side {
                        Side::Buy => quote.bid,
                        Side::Sell => quote.ask,
                    };
                    let hit_sl = p.stop_loss.is_some_and(|sl| match p.side {
                        Side::Buy => close_px <= sl,
                        Side::Sell => close_px >= sl,
                    });
                    let hit_tp = p.take_profit.is_some_and(|tp| match p.side {
                        Side::Buy => close_px >= tp,
                        Side::Sell => close_px <= tp,
                    });
                    if hit_sl || hit_tp {
                        Some((p.account_id.clone(), p.id.clone()))
                    } else {
                        None
                    }
                })
                .collect()
        };

        let already_closing: HashSet<PositionId> = self
            .closing_targets
            .read()
            .await
            .values()
            .cloned()
            .collect();

        for (acc_id, pos_id) in to_close {
            if !already_closing.contains(&pos_id) {
                let _ = self
                    .close_position(acc_id.as_str(), pos_id.as_str(), None)
                    .await;
            }
        }
    }

    pub async fn list_orders(&self, account_id: &str) -> Vec<Order> {
        let mut out: Vec<Order> = self
            .orders
            .read()
            .await
            .values()
            .filter(|o| o.account_id.as_str() == account_id)
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        out
    }

    pub async fn get_order(&self, account_id: &str, order_id: &str) -> Result<Order, OmsError> {
        let oid = OrderId(order_id.to_string());
        self.orders
            .read()
            .await
            .get(&oid)
            .filter(|o| o.account_id.as_str() == account_id)
            .cloned()
            .ok_or_else(|| OmsError::NotFound(format!("order {order_id}")))
    }

    pub async fn list_positions(&self, account_id: &str, open_only: bool) -> Vec<Position> {
        let mut out: Vec<Position> = self
            .positions
            .read()
            .await
            .values()
            .filter(|p| {
                p.account_id.as_str() == account_id
                    && (!open_only || p.status == PositionStatus::Open)
            })
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.opened_at));
        out
    }

    pub async fn list_all_open_positions(&self) -> Vec<Position> {
        self.positions
            .read()
            .await
            .values()
            .filter(|p| p.status == PositionStatus::Open)
            .cloned()
            .collect()
    }

    pub async fn open_positions_for_symbol(&self, symbol: &Symbol) -> Vec<Position> {
        self.positions
            .read()
            .await
            .values()
            .filter(|p| p.status == PositionStatus::Open && &p.symbol == symbol)
            .cloned()
            .collect()
    }

    pub async fn list_executions(&self, account_id: &str) -> Vec<Execution> {
        let mut out: Vec<Execution> = self
            .executions
            .read()
            .await
            .iter()
            .filter(|e| e.account_id.as_str() == account_id)
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.executed_at));
        out
    }

    pub async fn list_ledger(&self, account_id: &str) -> Vec<LedgerEntry> {
        self.ledger
            .read()
            .await
            .iter()
            .filter(|l| l.account_id.as_str() == account_id)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forexpro_domain::{
        AccountStatus, Instrument, RiskLimitsConfig, TradingEnvironment, UserId,
    };
    use forexpro_lp_core::LiquidityProvider;
    use forexpro_lp_sim::{SimulatorConfig, SimulatorLp};
    use std::time::Duration;

    #[tokio::test]
    async fn idempotent_order_submit_never_creates_duplicate_trade(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inst = Instrument {
            symbol: Symbol::new("EURUSD")?,
            base_currency: "EUR".to_string(),
            quote_currency: "USD".to_string(),
            digits: 5,
            pip_size: dec!(0.0001),
            contract_size: dec!(100000),
            min_lot: dec!(0.01),
            max_lot: dec!(50.00),
            lot_step: dec!(0.01),
            markup_points: 2,
            swap_long: dec!(0),
            swap_short: dec!(0),
            trading_enabled: true,
        };
        let agg = Arc::new(PriceAggregator::new(vec![inst], 2000));
        let risk = Arc::new(RiskEngine::new(RiskLimitsConfig {
            global_kill_switch: false,
            max_total_exposure_lots: dec!(100),
            max_price_deviation_points: 5000,
            max_orders_per_minute: 60,
            stale_quote_max_age_ms: 2000,
        }));
        let lp = Arc::new(SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 50,
            fill_delay_ms: 10,
            ..Default::default()
        }));
        lp.connect().await?;
        lp.subscribe(&[Symbol::new("EURUSD")?]).await?;

        let router = Arc::new(SmartOrderRouter::new(vec![lp.clone()]));
        router.mark_connected(lp.id(), true).await;

        let acc = Account {
            id: AccountId::new("acc_demo_1")?,
            user_id: UserId::new("usr_1")?,
            environment: TradingEnvironment::Demo,
            currency: "USD".to_string(),
            balance: dec!(10000.00),
            leverage: 100,
            margin_call_level: dec!(100),
            stop_out_level: dec!(50),
            status: AccountStatus::Active,
            created_at: Utc::now(),
        };

        let oms = Arc::new(OrderManagementSystem::new(agg, risk, router, vec![acc]));

        let mut lp_rx = lp.events();
        let oms_bg = Arc::clone(&oms);
        tokio::spawn(async move {
            while let Ok(ev) = lp_rx.recv().await {
                oms_bg.process_lp_event(ev).await;
            }
        });

        tokio::time::sleep(Duration::from_millis(120)).await;

        let cmd = SubmitOrderCommand {
            account_id: "acc_demo_1".to_string(),
            idempotency_key: "idem-abc-123".to_string(),
            symbol: Symbol::new("EURUSD")?,
            side: Side::Buy,
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Gtc,
            volume: dec!(0.10),
            limit_price: None,
            stop_price: None,
            stop_loss: Some(dec!(1.07000)),
            take_profit: Some(dec!(1.10000)),
            max_slippage_points: Some(10),
        };

        let o1 = oms.submit_order(cmd.clone()).await?;
        let o2 = oms.submit_order(cmd).await?;
        assert_eq!(o1.id, o2.id);

        tokio::time::sleep(Duration::from_millis(100)).await;
        let orders = oms.list_orders("acc_demo_1").await;
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].status, OrderStatus::Filled);

        let positions = oms.list_positions("acc_demo_1", true).await;
        assert_eq!(positions.len(), 1);
        let pos_id = positions[0].id.clone();

        let _close_ord = oms
            .close_position("acc_demo_1", pos_id.as_str(), None)
            .await?;
        tokio::time::sleep(Duration::from_millis(100)).await;

        let open_after = oms.list_positions("acc_demo_1", true).await;
        assert_eq!(open_after.len(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn timeout_queries_status_instead_of_resending_blindly(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let eurusd = Instrument {
            symbol: Symbol::new("EURUSD")?,
            base_currency: "EUR".to_string(),
            quote_currency: "USD".to_string(),
            digits: 5,
            pip_size: dec!(0.0001),
            contract_size: dec!(100000),
            min_lot: dec!(0.01),
            max_lot: dec!(50.00),
            lot_step: dec!(0.01),
            markup_points: 2,
            swap_long: dec!(0),
            swap_short: dec!(0),
            trading_enabled: true,
        };
        let agg = Arc::new(PriceAggregator::new(vec![eurusd], 2000));
        let risk = Arc::new(RiskEngine::new(RiskLimitsConfig {
            global_kill_switch: false,
            max_total_exposure_lots: dec!(100),
            max_price_deviation_points: 5000,
            max_orders_per_minute: 60,
            stale_quote_max_age_ms: 2000,
        }));
        let lp = Arc::new(SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 30,
            fill_delay_ms: 10,
            ..Default::default()
        }));
        lp.connect().await?;
        lp.subscribe(&[
            Symbol::new("EURUSD")?,
            Symbol::new("GBPUSD")?,
            Symbol::new("USDJPY")?,
        ])
        .await?;

        let router = Arc::new(SmartOrderRouter::new(vec![lp.clone()]));
        router.mark_connected(lp.id(), true).await;

        let acc = Account {
            id: AccountId::new("acc_demo_1")?,
            user_id: UserId::new("usr_1")?,
            environment: TradingEnvironment::Demo,
            currency: "USD".to_string(),
            balance: dec!(10000.00),
            leverage: 100,
            margin_call_level: dec!(100),
            stop_out_level: dec!(50),
            status: AccountStatus::Active,
            created_at: Utc::now(),
        };
        let oms = Arc::new(OrderManagementSystem::new(agg, risk, router, vec![acc]));

        let mut lp_rx = lp.events();
        let oms_bg = Arc::clone(&oms);
        tokio::spawn(async move {
            while let Ok(ev) = lp_rx.recv().await {
                oms_bg.process_lp_event(ev).await;
            }
        });

        tokio::time::sleep(Duration::from_millis(100)).await;

        // Next send times out at transport boundary; OMS must mark Unknown & query status
        lp.set_timeout_next_order(true).await;
        let ord = oms
            .submit_order(SubmitOrderCommand {
                account_id: "acc_demo_1".to_string(),
                idempotency_key: "idem-timeout-1".to_string(),
                symbol: Symbol::new("EURUSD")?,
                side: Side::Buy,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.10),
                limit_price: None,
                stop_price: None,
                stop_loss: None,
                take_profit: None,
                max_slippage_points: Some(10),
            })
            .await?;

        assert_eq!(ord.status, OrderStatus::Unknown);
        tokio::time::sleep(Duration::from_millis(100)).await;

        let resolved = oms.get_order("acc_demo_1", ord.id.as_str()).await?;
        assert_eq!(resolved.status, OrderStatus::Filled);
        assert_eq!(oms.list_orders("acc_demo_1").await.len(), 1);
        assert_eq!(oms.list_positions("acc_demo_1", true).await.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn unresolved_timeout_stays_unknown_until_resolved_and_partial_fills_work(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let eurusd = Instrument {
            symbol: Symbol::new("EURUSD")?,
            base_currency: "EUR".to_string(),
            quote_currency: "USD".to_string(),
            digits: 5,
            pip_size: dec!(0.0001),
            contract_size: dec!(100000),
            min_lot: dec!(0.01),
            max_lot: dec!(50.00),
            lot_step: dec!(0.01),
            markup_points: 2,
            swap_long: dec!(0),
            swap_short: dec!(0),
            trading_enabled: true,
        };
        let agg = Arc::new(PriceAggregator::new(vec![eurusd], 2000));
        let risk = Arc::new(RiskEngine::new(RiskLimitsConfig {
            global_kill_switch: false,
            max_total_exposure_lots: dec!(100),
            max_price_deviation_points: 5000,
            max_orders_per_minute: 60,
            stale_quote_max_age_ms: 2000,
        }));
        let lp = Arc::new(SimulatorLp::new(SimulatorConfig {
            quote_interval_ms: 30,
            fill_delay_ms: 25,
            ..Default::default()
        }));
        lp.connect().await?;
        lp.subscribe(&[Symbol::new("EURUSD")?]).await?;

        let router = Arc::new(SmartOrderRouter::new(vec![lp.clone()]));
        router.mark_connected(lp.id(), true).await;

        let acc = Account {
            id: AccountId::new("acc_demo_1")?,
            user_id: UserId::new("usr_1")?,
            environment: TradingEnvironment::Demo,
            currency: "USD".to_string(),
            balance: dec!(10000.00),
            leverage: 100,
            margin_call_level: dec!(100),
            stop_out_level: dec!(50),
            status: AccountStatus::Active,
            created_at: Utc::now(),
        };
        let oms = Arc::new(OrderManagementSystem::new(agg, risk, router, vec![acc]));

        let mut lp_rx = lp.events();
        let oms_bg = Arc::clone(&oms);
        tokio::spawn(async move {
            while let Ok(ev) = lp_rx.recv().await {
                oms_bg.process_lp_event(ev).await;
            }
        });

        tokio::time::sleep(Duration::from_millis(80)).await;

        // 1) Order is Sent (never Filled) before confirmed LP execution
        lp.set_partial_fill_ratio(Some(dec!(0.5))).await;
        let ord = oms
            .submit_order(SubmitOrderCommand {
                account_id: "acc_demo_1".to_string(),
                idempotency_key: "idem-partial-1".to_string(),
                symbol: Symbol::new("EURUSD")?,
                side: Side::Buy,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.20),
                limit_price: None,
                stop_price: None,
                stop_loss: Some(dec!(1.07000)),
                take_profit: Some(dec!(1.10000)),
                max_slippage_points: Some(10),
            })
            .await?;
        assert_eq!(ord.status, OrderStatus::Sent);

        tokio::time::sleep(Duration::from_millis(120)).await;
        let filled = oms.get_order("acc_demo_1", ord.id.as_str()).await?;
        assert_eq!(filled.status, OrderStatus::Filled);
        assert_eq!(filled.filled_volume, dec!(0.20));
        assert_eq!(oms.list_executions("acc_demo_1").await.len(), 2);

        // Partial close half of the position
        let positions = oms.list_positions("acc_demo_1", true).await;
        assert_eq!(positions.len(), 1);
        let pos_id = positions[0].id.clone();
        oms.modify_position(
            "acc_demo_1",
            pos_id.as_str(),
            Some(dec!(1.07500)),
            Some(dec!(1.10500)),
        )
        .await?;

        lp.set_partial_fill_ratio(None).await;
        let _ = oms
            .close_position("acc_demo_1", pos_id.as_str(), Some(dec!(0.10)))
            .await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let remaining = oms.list_positions("acc_demo_1", true).await;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].volume, dec!(0.10));

        // 2) Unresolved timeout remains Unknown until status query resolves it
        lp.set_unresolved_timeout_next_order(true).await;
        let unk = oms
            .submit_order(SubmitOrderCommand {
                account_id: "acc_demo_1".to_string(),
                idempotency_key: "idem-unresolved-1".to_string(),
                symbol: Symbol::new("EURUSD")?,
                side: Side::Sell,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.10),
                limit_price: None,
                stop_price: None,
                stop_loss: None,
                take_profit: None,
                max_slippage_points: Some(10),
            })
            .await?;
        assert_eq!(unk.status, OrderStatus::Unknown);
        tokio::time::sleep(Duration::from_millis(60)).await;
        let still_unknown = oms.get_order("acc_demo_1", unk.id.as_str()).await?;
        assert_eq!(still_unknown.status, OrderStatus::Unknown);

        lp.resolve_unresolved_order(&ClOrdId::new(unk.client_order_id.clone()), None)
            .await;
        let _ = oms
            .query_order_status("acc_demo_1", unk.id.as_str())
            .await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let now_filled = oms.get_order("acc_demo_1", unk.id.as_str()).await?;
        assert_eq!(now_filled.status, OrderStatus::Filled);
        Ok(())
    }
}
