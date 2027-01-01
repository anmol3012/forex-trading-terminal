use chrono::{DateTime, Duration, Utc};
use forexpro_domain::{
    calculate_commission, calculate_required_margin, Account, AccountId, AccountStatus,
    AggregatedQuote, Instrument, OrderType, Position, RiskLimitsConfig, Side,
};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::{HashMap, VecDeque};
use thiserror::Error;
use tokio::sync::RwLock;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RiskRejectReason {
    #[error("KILL_SWITCH_ACTIVE: global kill switch is enabled")]
    KillSwitchActive,

    #[error("ACCOUNT_SUSPENDED: account is not active for trading")]
    AccountNotActive,

    #[error("SYMBOL_DISABLED: trading is currently disabled for {0}")]
    SymbolDisabled(String),

    #[error("STALE_QUOTE: market quote for {0} is stale or unavailable")]
    StaleQuote(String),

    #[error("INVALID_VOLUME: {0}")]
    InvalidVolume(String),

    #[error("PRICE_DEVIATION: order price deviates too far from market")]
    PriceDeviation,

    #[error("RATE_LIMIT_EXCEEDED: order rate limit exceeded")]
    RateLimitExceeded,

    #[error("EXPOSURE_LIMIT: total open exposure limit exceeded")]
    ExposureLimitExceeded,

    #[error("INSUFFICIENT_MARGIN: required {required}, available free margin {free_margin}")]
    InsufficientMargin {
        required: Decimal,
        free_margin: Decimal,
    },

    #[error("CALCULATION_ERROR: {0}")]
    CalculationError(String),
}

impl RiskRejectReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::KillSwitchActive => "KILL_SWITCH_ACTIVE",
            Self::AccountNotActive => "ACCOUNT_SUSPENDED",
            Self::SymbolDisabled(_) => "SYMBOL_DISABLED",
            Self::StaleQuote(_) => "STALE_QUOTE",
            Self::InvalidVolume(_) => "INVALID_VOLUME",
            Self::PriceDeviation => "PRICE_DEVIATION",
            Self::RateLimitExceeded => "RATE_LIMIT_EXCEEDED",
            Self::ExposureLimitExceeded => "EXPOSURE_LIMIT",
            Self::InsufficientMargin { .. } => "INSUFFICIENT_MARGIN",
            Self::CalculationError(_) => "CALCULATION_ERROR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PreTradeContext<'a> {
    pub account: &'a Account,
    pub instrument: &'a Instrument,
    pub quote: Option<&'a AggregatedQuote>,
    pub open_positions: &'a [Position],
    pub equity: Decimal,
    pub margin_used: Decimal,
    pub base_to_usd: Decimal,
    pub side: Side,
    pub order_type: OrderType,
    pub volume: Decimal,
    pub requested_price: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreTradeCheckOutcome {
    pub estimated_price: Decimal,
    pub required_margin: Decimal,
    pub free_margin_after: Decimal,
    pub estimated_commission: Decimal,
}

pub struct RiskEngine {
    config: RwLock<RiskLimitsConfig>,
    rate_windows: RwLock<HashMap<AccountId, VecDeque<DateTime<Utc>>>>,
}

impl RiskEngine {
    pub fn new(config: RiskLimitsConfig) -> Self {
        Self {
            config: RwLock::new(config),
            rate_windows: RwLock::new(HashMap::new()),
        }
    }

    pub async fn config(&self) -> RiskLimitsConfig {
        self.config.read().await.clone()
    }

    pub async fn set_kill_switch(&self, enabled: bool) {
        self.config.write().await.global_kill_switch = enabled;
    }

    pub async fn update_config(&self, cfg: RiskLimitsConfig) {
        *self.config.write().await = cfg;
    }

    fn validate_lot_step(volume: Decimal, step: Decimal) -> bool {
        if step <= Decimal::ZERO {
            return false;
        }
        (volume % step).is_zero()
    }

    pub async fn check_preview(
        &self,
        ctx: &PreTradeContext<'_>,
    ) -> Result<PreTradeCheckOutcome, RiskRejectReason> {
        let cfg = self.config.read().await.clone();

        if cfg.global_kill_switch {
            return Err(RiskRejectReason::KillSwitchActive);
        }

        if ctx.account.status != AccountStatus::Active {
            return Err(RiskRejectReason::AccountNotActive);
        }

        if !ctx.instrument.trading_enabled {
            return Err(RiskRejectReason::SymbolDisabled(
                ctx.instrument.symbol.to_string(),
            ));
        }

        let quote = ctx
            .quote
            .ok_or_else(|| RiskRejectReason::StaleQuote(ctx.instrument.symbol.to_string()))?;
        if quote.stale {
            return Err(RiskRejectReason::StaleQuote(
                ctx.instrument.symbol.to_string(),
            ));
        }

        if ctx.volume < ctx.instrument.min_lot
            || ctx.volume > ctx.instrument.max_lot
            || !Self::validate_lot_step(ctx.volume, ctx.instrument.lot_step)
        {
            return Err(RiskRejectReason::InvalidVolume(format!(
                "volume {} must be between {} and {} in steps of {}",
                ctx.volume, ctx.instrument.min_lot, ctx.instrument.max_lot, ctx.instrument.lot_step
            )));
        }

        let market_price = match ctx.side {
            Side::Buy => quote.ask,
            Side::Sell => quote.bid,
        };

        let estimated_price = match ctx.order_type {
            OrderType::Market => market_price,
            OrderType::Limit | OrderType::Stop | OrderType::StopLimit => {
                let px = ctx
                    .requested_price
                    .ok_or(RiskRejectReason::PriceDeviation)?;
                if px <= Decimal::ZERO {
                    return Err(RiskRejectReason::PriceDeviation);
                }
                let pt = {
                    let mut s = Decimal::ONE;
                    for _ in 0..ctx.instrument.digits {
                        s /= dec!(10);
                    }
                    s
                };
                let max_dev = pt * Decimal::from(cfg.max_price_deviation_points);
                if (px - market_price).abs() > max_dev {
                    return Err(RiskRejectReason::PriceDeviation);
                }
                px
            }
        };

        let current_lots: Decimal = ctx.open_positions.iter().map(|p| p.volume).sum();
        if current_lots + ctx.volume > cfg.max_total_exposure_lots {
            return Err(RiskRejectReason::ExposureLimitExceeded);
        }

        let base_to_usd = if ctx.instrument.quote_currency == "USD" {
            estimated_price
        } else {
            ctx.base_to_usd
        };

        let required_margin = calculate_required_margin(
            ctx.instrument,
            ctx.volume,
            estimated_price,
            ctx.account.leverage,
            base_to_usd,
        )
        .map_err(|e| RiskRejectReason::CalculationError(e.to_string()))?;

        let estimated_commission = calculate_commission(ctx.volume)
            .map_err(|e| RiskRejectReason::CalculationError(e.to_string()))?;

        let free_margin = ctx.equity - ctx.margin_used;
        if free_margin < required_margin + estimated_commission {
            return Err(RiskRejectReason::InsufficientMargin {
                required: required_margin + estimated_commission,
                free_margin,
            });
        }

        Ok(PreTradeCheckOutcome {
            estimated_price,
            required_margin,
            free_margin_after: (free_margin - required_margin - estimated_commission).round_dp(2),
            estimated_commission,
        })
    }

    /// Runs full pre-trade checks plus rate-limit accounting for actual order submission.
    pub async fn validate_and_record_order(
        &self,
        ctx: &PreTradeContext<'_>,
    ) -> Result<PreTradeCheckOutcome, RiskRejectReason> {
        let cfg = self.config.read().await.clone();
        {
            let now = Utc::now();
            let cutoff = now - Duration::seconds(60);
            let mut windows = self.rate_windows.write().await;
            let q = windows.entry(ctx.account.id.clone()).or_default();
            while q.front().is_some_and(|ts| *ts < cutoff) {
                q.pop_front();
            }
            if q.len() >= cfg.max_orders_per_minute as usize {
                return Err(RiskRejectReason::RateLimitExceeded);
            }
            q.push_back(now);
        }

        self.check_preview(ctx).await
    }

    /// Evaluates whether margin level has breached Margin Call or Stop-Out thresholds.
    pub fn evaluate_margin_health(
        account: &Account,
        equity: Decimal,
        margin_used: Decimal,
    ) -> MarginHealth {
        if margin_used <= Decimal::ZERO {
            return MarginHealth::Healthy;
        }
        let level_pct = (equity / margin_used) * dec!(100);
        if level_pct <= account.stop_out_level {
            MarginHealth::StopOut { level_pct }
        } else if level_pct <= account.margin_call_level {
            MarginHealth::MarginCall { level_pct }
        } else {
            MarginHealth::Healthy
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarginHealth {
    Healthy,
    MarginCall { level_pct: Decimal },
    StopOut { level_pct: Decimal },
}

#[cfg(test)]
mod tests {
    use super::*;
    use forexpro_domain::{Symbol, TradingEnvironment, UserId};

    fn fixture_account(balance: Decimal) -> Account {
        Account {
            id: AccountId("acc_demo_1".to_string()),
            user_id: UserId("usr_1".to_string()),
            environment: TradingEnvironment::Demo,
            currency: "USD".to_string(),
            balance,
            leverage: 100,
            margin_call_level: dec!(100),
            stop_out_level: dec!(50),
            status: AccountStatus::Active,
            created_at: Utc::now(),
        }
    }

    fn fixture_instrument() -> Result<Instrument, forexpro_domain::DomainError> {
        Ok(Instrument {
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
        })
    }

    fn fixture_quote(sym: Symbol) -> AggregatedQuote {
        AggregatedQuote {
            symbol: sym,
            bid: dec!(1.08450),
            ask: dec!(1.08456),
            spread_points: 6,
            high_24h: dec!(1.08900),
            low_24h: dec!(1.08100),
            best_bid_lp: "lp-sim-1".to_string(),
            best_ask_lp: "lp-sim-1".to_string(),
            stale: false,
            ts: Utc::now(),
        }
    }

    #[tokio::test]
    async fn rejects_when_insufficient_margin_or_kill_switch(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let risk = RiskEngine::new(RiskLimitsConfig {
            global_kill_switch: false,
            max_total_exposure_lots: dec!(100),
            max_price_deviation_points: 5000,
            max_orders_per_minute: 60,
            stale_quote_max_age_ms: 2000,
        });

        let inst = fixture_instrument()?;
        let quote = fixture_quote(inst.symbol.clone());
        let poor_acc = fixture_account(dec!(50.00));

        let res = risk
            .validate_and_record_order(&PreTradeContext {
                account: &poor_acc,
                instrument: &inst,
                quote: Some(&quote),
                open_positions: &[],
                equity: dec!(50.00),
                margin_used: Decimal::ZERO,
                base_to_usd: quote.ask,
                side: Side::Buy,
                order_type: OrderType::Market,
                volume: dec!(0.10),
                requested_price: None,
            })
            .await;

        assert!(matches!(
            res,
            Err(RiskRejectReason::InsufficientMargin { .. })
        ));

        risk.set_kill_switch(true).await;
        let rich_acc = fixture_account(dec!(10000.00));
        let res_ks = risk
            .validate_and_record_order(&PreTradeContext {
                account: &rich_acc,
                instrument: &inst,
                quote: Some(&quote),
                open_positions: &[],
                equity: dec!(10000.00),
                margin_used: Decimal::ZERO,
                base_to_usd: quote.ask,
                side: Side::Buy,
                order_type: OrderType::Market,
                volume: dec!(0.10),
                requested_price: None,
            })
            .await;
        assert_eq!(res_ks, Err(RiskRejectReason::KillSwitchActive));
        Ok(())
    }
}
