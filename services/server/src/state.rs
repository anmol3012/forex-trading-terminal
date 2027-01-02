use crate::auth::{AccessClaims, AuthConfig, AuthService};
use crate::config::AppConfig;
use crate::db::Database;
use chrono::Utc;
use forexpro_aggregator::PriceAggregator;
use forexpro_domain::{
    Account, AccountId, AccountStatus, AuditLogEntry, Instrument, Order, Position,
    RiskLimitsConfig, Symbol, TradingEnvironment, UserId,
};
use forexpro_lp_core::{LiquidityProvider, LpEvent};
use forexpro_lp_sim::{SimulatorConfig, SimulatorLp};
use forexpro_oms::{OmsDomainEvent, OrderManagementSystem, SmartOrderRouter};
use forexpro_protocol::{OrderDto, PositionDto, QuoteDto, WsEnvelope};
use forexpro_risk::RiskEngine;
use metrics_exporter_prometheus::PrometheusHandle;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};

#[derive(Debug, Clone)]
pub struct WsBroadcastItem {
    pub account_id: Option<String>,
    pub envelope: WsEnvelope,
}

pub struct AppState {
    pub auth: Arc<AuthService>,
    pub oms: Arc<OrderManagementSystem>,
    pub lp_sim: Arc<SimulatorLp>,
    pub db: Option<Database>,
    pub audit_log: RwLock<Vec<AuditLogEntry>>,
    pub ws_seq: AtomicU64,
    pub ws_replay: RwLock<VecDeque<WsBroadcastItem>>,
    pub ws_tx: broadcast::Sender<WsBroadcastItem>,
    pub environment: String,
    pub google_client_id: Option<String>,
    pub http: reqwest::Client,
    pub prometheus: Option<PrometheusHandle>,
}

impl AppState {
    pub async fn bootstrap(
        cfg: &AppConfig,
        db: Option<Database>,
        prometheus: Option<PrometheusHandle>,
    ) -> Arc<Self> {
        let auth_cfg = AuthConfig {
            access_secret: cfg.jwt_access_secret.clone(),
            refresh_secret: cfg.jwt_refresh_secret.clone(),
            access_ttl_secs: cfg.access_token_ttl_secs,
            refresh_ttl_secs: cfg.refresh_token_ttl_secs,
        };
        let instruments = default_instruments();
        let agg = Arc::new(PriceAggregator::new(
            instruments,
            cfg.stale_quote_max_age_ms,
        ));
        let risk = Arc::new(RiskEngine::new(RiskLimitsConfig {
            global_kill_switch: false,
            max_total_exposure_lots: dec!(200.00),
            max_price_deviation_points: 5000,
            max_orders_per_minute: cfg.rate_limit_orders_per_min,
            stale_quote_max_age_ms: cfg.stale_quote_max_age_ms.max(500) as u64,
        }));

        let lp_sim = Arc::new(SimulatorLp::new(SimulatorConfig {
            lp_id: "lp-sim-1".to_string(),
            quote_interval_ms: cfg.lp_sim_quote_interval_ms,
            fill_delay_ms: cfg.lp_sim_fill_delay_ms,
            ..SimulatorConfig::default()
        }));
        let _ = lp_sim.connect().await;
        let default_syms: Vec<Symbol> =
            ["EURUSD", "GBPUSD", "USDJPY", "USDCHF", "AUDUSD", "XAUUSD"]
                .iter()
                .filter_map(|s| Symbol::new(*s).ok())
                .collect();
        let _ = lp_sim.subscribe(&default_syms).await;

        let router = Arc::new(SmartOrderRouter::new(vec![lp_sim.clone()]));
        router.mark_connected(lp_sim.id(), true).await;

        let demo_account = build_demo_account("usr_trader_1", "acc_demo_1");

        let oms = Arc::new(OrderManagementSystem::new(
            agg,
            risk,
            router,
            vec![demo_account],
        ));
        let auth = Arc::new(AuthService::new(auth_cfg));
        let (ws_tx, _) = broadcast::channel(4096);
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let state = Arc::new(Self {
            auth,
            oms,
            lp_sim,
            db,
            audit_log: RwLock::new(vec![AuditLogEntry {
                id: 1,
                actor_user_id: None,
                action: "SYSTEM_BOOT".to_string(),
                target_type: "environment".to_string(),
                target_id: Some("DEMO".to_string()),
                details_json: serde_json::json!({ "compliance": "demo_only" }),
                created_at: Utc::now(),
            }]),
            ws_seq: AtomicU64::new(1),
            ws_replay: RwLock::new(VecDeque::with_capacity(2048)),
            ws_tx,
            environment: cfg.trading_env.clone(),
            google_client_id: cfg.google_client_id.clone(),
            http,
            prometheus,
        });

        state.spawn_event_pipelines();
        state
    }

    pub async fn provision_demo_account(&self, user_id: &str, account_id: &str) -> bool {
        let account = build_demo_account(user_id, account_id);
        self.oms.ensure_account(account).await
    }

    fn spawn_event_pipelines(self: &Arc<Self>) {
        // 1) Forward LP events into OMS & publish quote updates to WS
        let state_lp = Arc::clone(self);
        let mut lp_rx = self.lp_sim.events();
        tokio::spawn(async move {
            loop {
                match lp_rx.recv().await {
                    Ok(ev) => {
                        let is_quote = matches!(ev, LpEvent::Quote(_));
                        let sym_opt = if let LpEvent::Quote(ref raw) = ev {
                            Some(raw.symbol.clone())
                        } else {
                            None
                        };
                        state_lp.oms.process_lp_event(ev).await;
                        if is_quote {
                            if let Some(sym) = sym_opt {
                                if let Some(q) = state_lp.oms.aggregator().latest_quote(&sym).await
                                {
                                    metrics::counter!("forexpro_quotes_ingested_total")
                                        .increment(1);
                                    let dto = quote_to_dto(&q);
                                    if let Ok(val) = serde_json::to_value(&dto) {
                                        state_lp.publish_ws(None, "quote.updated", val).await;
                                    }
                                    // Stream server-calculated P&L & equity updates for open positions on this symbol
                                    let open_for_sym =
                                        state_lp.oms.open_positions_for_symbol(&sym).await;
                                    if !open_for_sym.is_empty() {
                                        let inst =
                                            state_lp.oms.aggregator().get_instrument(&sym).await;
                                        let cs =
                                            inst.as_ref().map_or(dec!(100000), |i| i.contract_size);
                                        let mut affected_accounts =
                                            std::collections::HashSet::new();
                                        for pos in open_for_sym {
                                            let mark = match pos.side {
                                                forexpro_domain::Side::Buy => q.bid,
                                                forexpro_domain::Side::Sell => q.ask,
                                            };
                                            let q_to_usd = if let Some(ref i) = inst {
                                                state_lp
                                                    .oms
                                                    .aggregator()
                                                    .usd_conversion_rates(i, mark)
                                                    .await
                                                    .1
                                            } else {
                                                Decimal::ONE
                                            };
                                            let pdto = position_to_dto(&pos, mark, cs, q_to_usd);
                                            if let Ok(pval) = serde_json::to_value(&pdto) {
                                                let acc_str = pos.account_id.as_str().to_string();
                                                affected_accounts.insert(acc_str.clone());
                                                state_lp
                                                    .publish_ws(
                                                        Some(acc_str),
                                                        "position.updated",
                                                        pval,
                                                    )
                                                    .await;
                                            }
                                        }
                                        for acc_id in affected_accounts {
                                            if let Ok(summary) =
                                                build_account_summary_dto(&state_lp.oms, &acc_id)
                                                    .await
                                            {
                                                if let Ok(aval) = serde_json::to_value(&summary) {
                                                    state_lp
                                                        .publish_ws(
                                                            Some(acc_id),
                                                            "account.updated",
                                                            aval,
                                                        )
                                                        .await;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        // 2) Forward OMS order/position/account events to WS
        let state_oms = Arc::clone(self);
        let mut oms_rx = self.oms.subscribe_events();
        tokio::spawn(async move {
            loop {
                match oms_rx.recv().await {
                    Ok(ev) => match ev {
                        OmsDomainEvent::OrderUpdated(order) => {
                            metrics::counter!("forexpro_order_events_total").increment(1);
                            if let Some(ref db) = state_oms.db {
                                if let Err(err) = db.upsert_order(&order).await {
                                    tracing::error!(order_id = %order.id, error = %err, "failed to persist order update");
                                }
                            }
                            let dto = order_to_dto(&order);
                            if let Ok(val) = serde_json::to_value(&dto) {
                                state_oms
                                    .publish_ws(
                                        Some(order.account_id.as_str().to_string()),
                                        "order.updated",
                                        val,
                                    )
                                    .await;
                            }
                        }
                        OmsDomainEvent::PositionUpdated(pos) => {
                            if let Some(ref db) = state_oms.db {
                                if let Err(err) = db.upsert_position(&pos).await {
                                    tracing::error!(position_id = %pos.id, error = %err, "failed to persist position update");
                                }
                            }
                            let dto = build_position_dto(&state_oms.oms, &pos).await;
                            if let Ok(val) = serde_json::to_value(&dto) {
                                state_oms
                                    .publish_ws(
                                        Some(pos.account_id.as_str().to_string()),
                                        "position.updated",
                                        val,
                                    )
                                    .await;
                            }
                        }
                        OmsDomainEvent::AccountUpdated(acc) => {
                            if let Some(ref db) = state_oms.db {
                                if let Err(err) = db
                                    .update_account_balance(acc.id.as_str(), acc.balance)
                                    .await
                                {
                                    tracing::error!(account_id = %acc.id, error = %err, "failed to persist account balance");
                                }
                            }
                            if let Ok(summary) =
                                build_account_summary_dto(&state_oms.oms, acc.id.as_str()).await
                            {
                                let account_id_str = summary.account_id.clone();
                                if let Ok(val) = serde_json::to_value(&summary) {
                                    state_oms
                                        .publish_ws(Some(account_id_str), "account.updated", val)
                                        .await;
                                }
                            }
                        }
                        OmsDomainEvent::ExecutionCreated(exec) => {
                            if let Some(ref db) = state_oms.db {
                                if let Err(err) = db.insert_execution(&exec).await {
                                    tracing::error!(exec_id = %exec.id, error = %err, "failed to persist execution");
                                }
                            }
                        }
                        OmsDomainEvent::LedgerAppended(entry) => {
                            if let Some(ref db) = state_oms.db {
                                if let Err(err) = db.append_ledger_entry(&entry).await {
                                    tracing::error!(entry_id = entry.id, error = %err, "failed to persist ledger entry");
                                }
                            }
                        }
                    },
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    pub fn current_seq(&self) -> u64 {
        self.ws_seq.load(Ordering::SeqCst).saturating_sub(1)
    }

    pub async fn publish_ws(
        &self,
        account_id: Option<String>,
        msg_type: &str,
        data: serde_json::Value,
    ) {
        let seq = self.ws_seq.fetch_add(1, Ordering::SeqCst);
        let env = WsEnvelope::new(msg_type, seq, data);
        let item = WsBroadcastItem {
            account_id,
            envelope: env,
        };
        {
            let mut replay = self.ws_replay.write().await;
            replay.push_back(item.clone());
            while replay.len() > 2000 {
                replay.pop_front();
            }
        }
        let _ = self.ws_tx.send(item);
    }

    pub async fn record_audit(
        &self,
        actor: Option<&AccessClaims>,
        action: &str,
        target_type: &str,
        target_id: Option<String>,
        details: serde_json::Value,
    ) {
        let entry = AuditLogEntry {
            id: 0,
            actor_user_id: actor.map(|c| UserId(c.sub.clone())),
            action: action.to_string(),
            target_type: target_type.to_string(),
            target_id,
            details_json: details,
            created_at: Utc::now(),
        };
        if let Some(ref db) = self.db {
            let _ = db.insert_audit_log(&entry).await;
        }
        let mut log = self.audit_log.write().await;
        let id = (log.len() as u64) + 1;
        let mut stored = entry;
        stored.id = id;
        log.push(stored);
    }
}

pub fn build_demo_account(user_id: &str, account_id: &str) -> Account {
    Account {
        id: AccountId(account_id.to_string()),
        user_id: UserId(user_id.to_string()),
        environment: TradingEnvironment::Demo,
        currency: "USD".to_string(),
        balance: dec!(100000.00),
        leverage: 100,
        margin_call_level: dec!(100.00),
        stop_out_level: dec!(50.00),
        status: AccountStatus::Active,
        created_at: Utc::now(),
    }
}

pub fn default_instruments() -> Vec<Instrument> {
    let specs = [
        ("EURUSD", "EUR", "USD", 5, dec!(0.0001), 2),
        ("GBPUSD", "GBP", "USD", 5, dec!(0.0001), 3),
        ("USDJPY", "USD", "JPY", 3, dec!(0.01), 3),
        ("USDCHF", "USD", "CHF", 5, dec!(0.0001), 3),
        ("AUDUSD", "AUD", "USD", 5, dec!(0.0001), 3),
        ("XAUUSD", "XAU", "USD", 2, dec!(0.01), 10),
    ];
    specs
        .into_iter()
        .filter_map(|(sym, base, quote, digits, pip, markup)| {
            Some(Instrument {
                symbol: Symbol::new(sym).ok()?,
                base_currency: base.to_string(),
                quote_currency: quote.to_string(),
                digits,
                pip_size: pip,
                contract_size: if sym == "XAUUSD" {
                    dec!(100)
                } else {
                    dec!(100000)
                },
                min_lot: dec!(0.01),
                max_lot: dec!(50.00),
                lot_step: dec!(0.01),
                markup_points: markup,
                swap_long: dec!(-4.50),
                swap_short: dec!(1.20),
                trading_enabled: true,
            })
        })
        .collect()
}

pub fn quote_to_dto(q: &forexpro_domain::AggregatedQuote) -> QuoteDto {
    QuoteDto {
        symbol: q.symbol.to_string(),
        bid: q.bid,
        ask: q.ask,
        spread_points: q.spread_points,
        high_24h: q.high_24h,
        low_24h: q.low_24h,
        stale: q.stale,
        ts: q.ts,
    }
}

pub fn order_to_dto(o: &Order) -> OrderDto {
    OrderDto {
        id: o.id.as_str().to_string(),
        client_order_id: o.client_order_id.clone(),
        symbol: o.symbol.to_string(),
        side: o.side.to_string(),
        order_type: o.order_type.to_string(),
        time_in_force: o.time_in_force.to_string(),
        volume: o.volume,
        filled_volume: o.filled_volume,
        limit_price: o.limit_price,
        stop_price: o.stop_price,
        stop_loss: o.stop_loss,
        take_profit: o.take_profit,
        avg_fill_price: o.avg_fill_price,
        status: o.status.to_string(),
        reject_reason: o.reject_reason.clone(),
        created_at: o.created_at,
        updated_at: o.updated_at,
    }
}

pub fn position_to_dto(
    p: &Position,
    mark_price: Decimal,
    contract_size: Decimal,
    quote_to_usd: Decimal,
) -> PositionDto {
    let unrealized = if p.status == forexpro_domain::PositionStatus::Open {
        forexpro_domain::calculate_unrealized_pnl(
            p.side,
            p.volume,
            contract_size,
            p.open_price,
            mark_price,
            quote_to_usd,
        )
        .unwrap_or(Decimal::ZERO)
    } else {
        Decimal::ZERO
    };
    PositionDto {
        id: p.id.as_str().to_string(),
        symbol: p.symbol.to_string(),
        side: p.side.to_string(),
        volume: p.volume,
        open_price: p.open_price,
        current_price: mark_price,
        stop_loss: p.stop_loss,
        take_profit: p.take_profit,
        unrealized_pnl: unrealized,
        realized_pnl: p.realized_pnl,
        swap: p.swap,
        status: match p.status {
            forexpro_domain::PositionStatus::Open => "open".to_string(),
            forexpro_domain::PositionStatus::Closed => "closed".to_string(),
        },
        opened_at: p.opened_at,
        closed_at: p.closed_at,
    }
}

pub async fn build_position_dto(oms: &OrderManagementSystem, p: &Position) -> PositionDto {
    let mark = if let Some(cp) = p.close_price {
        cp
    } else {
        oms.aggregator()
            .latest_quote(&p.symbol)
            .await
            .map(|q| match p.side {
                forexpro_domain::Side::Buy => q.bid,
                forexpro_domain::Side::Sell => q.ask,
            })
            .unwrap_or(p.open_price)
    };
    let inst = oms.aggregator().get_instrument(&p.symbol).await;
    let q_to_usd = if let Some(ref i) = inst {
        oms.aggregator().usd_conversion_rates(i, mark).await.1
    } else {
        Decimal::ONE
    };
    let contract_size = inst.map_or(dec!(100000), |i| i.contract_size);
    position_to_dto(p, mark, contract_size, q_to_usd)
}

pub async fn build_account_summary_dto(
    oms: &OrderManagementSystem,
    account_id: &str,
) -> Result<forexpro_protocol::AccountSummaryDto, forexpro_oms::OmsError> {
    let (acc, eq, mu, fm, ml) = oms.compute_account_metrics(account_id).await?;
    Ok(forexpro_protocol::AccountSummaryDto {
        account_id: acc.id.as_str().to_string(),
        environment: acc.environment.to_string(),
        currency: acc.currency,
        leverage: acc.leverage,
        balance: acc.balance,
        equity: eq,
        margin_used: mu,
        free_margin: fm,
        margin_level_pct: ml,
        unrealized_pnl: (eq - acc.balance).round_dp(2),
        status: match acc.status {
            AccountStatus::Active => "active",
            AccountStatus::Suspended => "suspended",
            AccountStatus::CloseOnly => "close_only",
        }
        .to_string(),
    })
}
