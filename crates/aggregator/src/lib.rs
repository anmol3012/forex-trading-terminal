use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Utc};
use forexpro_domain::{
    apply_markup, spread_points, AggregatedQuote, Candle, Instrument, RawQuote, Symbol, Timeframe,
};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::{HashMap, VecDeque};
use tokio::sync::RwLock;

#[derive(Debug, Clone)]
struct HighLowTracker {
    high: Decimal,
    low: Decimal,
}

pub struct PriceAggregator {
    stale_max_age_ms: RwLock<i64>,
    raw_by_symbol: RwLock<HashMap<Symbol, HashMap<String, RawQuote>>>,
    aggregated: RwLock<HashMap<Symbol, AggregatedQuote>>,
    high_low: RwLock<HashMap<Symbol, HighLowTracker>>,
    candles: RwLock<HashMap<(Symbol, Timeframe), VecDeque<Candle>>>,
    instruments: RwLock<HashMap<Symbol, Instrument>>,
}

impl PriceAggregator {
    pub fn new(instruments: Vec<Instrument>, stale_max_age_ms: i64) -> Self {
        let mut inst_map = HashMap::new();
        let mut candle_map = HashMap::new();
        let now = Utc::now();

        for inst in instruments {
            let sym = inst.symbol.clone();
            let seed_px = match sym.as_str() {
                "EURUSD" => dec!(1.08450),
                "GBPUSD" => dec!(1.26720),
                "USDJPY" => dec!(153.420),
                "USDCHF" => dec!(0.88410),
                "AUDUSD" => dec!(0.65420),
                "XAUUSD" => dec!(2645.20),
                _ => dec!(1.00000),
            };
            for tf in [
                Timeframe::M1,
                Timeframe::M5,
                Timeframe::M15,
                Timeframe::H1,
                Timeframe::H4,
                Timeframe::D1,
            ] {
                candle_map.insert(
                    (sym.clone(), tf),
                    Self::seed_candles(&sym, tf, seed_px, inst.pip_size, now, 120),
                );
            }
            inst_map.insert(sym, inst);
        }

        Self {
            stale_max_age_ms: RwLock::new(stale_max_age_ms.max(500)),
            raw_by_symbol: RwLock::new(HashMap::new()),
            aggregated: RwLock::new(HashMap::new()),
            high_low: RwLock::new(HashMap::new()),
            candles: RwLock::new(candle_map),
            instruments: RwLock::new(inst_map),
        }
    }

    fn bucket_start(ts: DateTime<Utc>, tf: Timeframe) -> DateTime<Utc> {
        let secs = tf.seconds();
        let epoch = ts.timestamp();
        let bucket = epoch - epoch.rem_euclid(secs);
        Utc.timestamp_opt(bucket, 0).single().unwrap_or(ts)
    }

    fn seed_candles(
        symbol: &Symbol,
        tf: Timeframe,
        end_price: Decimal,
        pip_size: Decimal,
        now: DateTime<Utc>,
        count: usize,
    ) -> VecDeque<Candle> {
        let mut deque = VecDeque::with_capacity(count);
        let step_secs = tf.seconds();
        let current_bucket = Self::bucket_start(now, tf);
        let mut price = end_price - (pip_size * Decimal::from(15));

        for i in (0..count).rev() {
            let open_time = current_bucket - ChronoDuration::seconds(step_secs * (i as i64));
            let wave = ((i % 7) as i64 - 3) * 2;
            let delta = pip_size * Decimal::from(wave);
            let open = price;
            let close = (open + delta).max(pip_size);
            let high = open.max(close) + pip_size * dec!(2);
            let low = (open.min(close) - pip_size * dec!(2)).max(pip_size);
            deque.push_back(Candle {
                symbol: symbol.clone(),
                timeframe: tf,
                open_time,
                open,
                high,
                low,
                close,
                volume: 40 + ((i as u64 * 17) % 120),
            });
            price = close;
        }
        deque
    }

    pub async fn update_instrument(&self, instrument: Instrument) {
        self.instruments
            .write()
            .await
            .insert(instrument.symbol.clone(), instrument);
    }

    pub async fn set_stale_max_age_ms(&self, ms: i64) {
        *self.stale_max_age_ms.write().await = ms.max(250);
    }

    pub async fn instruments(&self) -> Vec<Instrument> {
        let mut list: Vec<Instrument> = self.instruments.read().await.values().cloned().collect();
        list.sort_by(|a, b| a.symbol.as_str().cmp(b.symbol.as_str()));
        list
    }

    pub async fn get_instrument(&self, symbol: &Symbol) -> Option<Instrument> {
        self.instruments.read().await.get(symbol).cloned()
    }

    /// Processes an incoming LP quote, discarding crossed or outlier ticks, and returns an updated AggregatedQuote.
    pub async fn ingest_quote(&self, raw: RawQuote) -> Option<AggregatedQuote> {
        if raw.bid <= Decimal::ZERO || raw.ask <= Decimal::ZERO || raw.bid >= raw.ask {
            // Drop invalid or crossed LP quote
            return None;
        }

        let inst = self.instruments.read().await.get(&raw.symbol).cloned()?;
        let now = Utc::now();
        let max_age_ms = *self.stale_max_age_ms.read().await;

        // Outlier filter against previous aggregated mid (>5% instantaneous jump rejected when fresh quote exists)
        if let Some(prev) = self.aggregated.read().await.get(&raw.symbol) {
            if !prev.stale {
                let prev_mid = (prev.bid + prev.ask) / dec!(2);
                let new_mid = (raw.bid + raw.ask) / dec!(2);
                if prev_mid > Decimal::ZERO {
                    let ratio = ((new_mid - prev_mid).abs()) / prev_mid;
                    if ratio > dec!(0.05) {
                        tracing::warn!(symbol = %raw.symbol, lp = %raw.lp_id, "dropped outlier quote");
                        return None;
                    }
                }
            }
        }

        let mut raw_map = self.raw_by_symbol.write().await;
        let per_lp = raw_map.entry(raw.symbol.clone()).or_default();
        per_lp.insert(raw.lp_id.clone(), raw.clone());

        let cutoff = now - ChronoDuration::milliseconds(max_age_ms);
        let fresh: Vec<&RawQuote> = per_lp.values().filter(|q| q.ts >= cutoff).collect();

        if fresh.is_empty() {
            return None;
        }

        let best_bid = fresh.iter().max_by_key(|q| q.bid)?;
        let best_ask = fresh.iter().min_by_key(|q| q.ask)?;

        if best_bid.bid >= best_ask.ask {
            // Crossed aggregated book across LPs; fallback to best single LP
            let single = fresh.first()?;
            let (bid, ask) =
                apply_markup(single.bid, single.ask, inst.digits, inst.markup_points).ok()?;
            return self
                .commit_aggregated(
                    &inst,
                    bid,
                    ask,
                    single.lp_id.clone(),
                    single.lp_id.clone(),
                    now,
                )
                .await;
        }

        let (bid, ask) =
            apply_markup(best_bid.bid, best_ask.ask, inst.digits, inst.markup_points).ok()?;
        self.commit_aggregated(
            &inst,
            bid,
            ask,
            best_bid.lp_id.clone(),
            best_ask.lp_id.clone(),
            now,
        )
        .await
    }

    async fn commit_aggregated(
        &self,
        inst: &Instrument,
        bid: Decimal,
        ask: Decimal,
        best_bid_lp: String,
        best_ask_lp: String,
        ts: DateTime<Utc>,
    ) -> Option<AggregatedQuote> {
        let spread = spread_points(bid, ask, inst.digits).ok()?;
        let mid = ((bid + ask) / dec!(2)).round_dp(inst.digits);

        let (high_24h, low_24h) = {
            let mut hl = self.high_low.write().await;
            let entry = hl
                .entry(inst.symbol.clone())
                .or_insert_with(|| HighLowTracker {
                    high: mid,
                    low: mid,
                });
            if mid > entry.high {
                entry.high = mid;
            }
            if mid < entry.low {
                entry.low = mid;
            }
            (entry.high, entry.low)
        };

        let agg = AggregatedQuote {
            symbol: inst.symbol.clone(),
            bid,
            ask,
            spread_points: spread,
            high_24h,
            low_24h,
            best_bid_lp,
            best_ask_lp,
            stale: false,
            ts,
        };

        self.aggregated
            .write()
            .await
            .insert(inst.symbol.clone(), agg.clone());

        self.update_candles(&inst.symbol, mid, ts).await;
        Some(agg)
    }

    async fn update_candles(&self, symbol: &Symbol, price: Decimal, ts: DateTime<Utc>) {
        let mut candles = self.candles.write().await;
        for tf in [
            Timeframe::M1,
            Timeframe::M5,
            Timeframe::M15,
            Timeframe::H1,
            Timeframe::H4,
            Timeframe::D1,
        ] {
            let bucket = Self::bucket_start(ts, tf);
            let deque = candles.entry((symbol.clone(), tf)).or_default();
            if let Some(last) = deque.back_mut() {
                if last.open_time == bucket {
                    if price > last.high {
                        last.high = price;
                    }
                    if price < last.low {
                        last.low = price;
                    }
                    last.close = price;
                    last.volume = last.volume.saturating_add(1);
                    continue;
                }
            }
            deque.push_back(Candle {
                symbol: symbol.clone(),
                timeframe: tf,
                open_time: bucket,
                open: price,
                high: price,
                low: price,
                close: price,
                volume: 1,
            });
            while deque.len() > 500 {
                deque.pop_front();
            }
        }
    }

    fn mark_staleness(
        mut q: AggregatedQuote,
        now: DateTime<Utc>,
        max_age_ms: i64,
    ) -> AggregatedQuote {
        q.stale = (now - q.ts).num_milliseconds() > max_age_ms;
        q
    }

    pub async fn latest_quote(&self, symbol: &Symbol) -> Option<AggregatedQuote> {
        let max_age_ms = *self.stale_max_age_ms.read().await;
        let now = Utc::now();
        let q = self.aggregated.read().await.get(symbol).cloned()?;
        Some(Self::mark_staleness(q, now, max_age_ms))
    }

    pub async fn all_quotes(&self) -> Vec<AggregatedQuote> {
        let max_age_ms = *self.stale_max_age_ms.read().await;
        let now = Utc::now();
        let mut out: Vec<AggregatedQuote> = self
            .aggregated
            .read()
            .await
            .values()
            .cloned()
            .map(|q| Self::mark_staleness(q, now, max_age_ms))
            .collect();
        out.sort_by(|a, b| a.symbol.as_str().cmp(b.symbol.as_str()));
        out
    }

    pub async fn candles(
        &self,
        symbol: &Symbol,
        timeframe: Timeframe,
        limit: usize,
    ) -> Vec<Candle> {
        let guard = self.candles.read().await;
        match guard.get(&(symbol.clone(), timeframe)) {
            Some(deque) => {
                let take = limit.clamp(1, 500);
                let skip = deque.len().saturating_sub(take);
                deque.iter().skip(skip).cloned().collect()
            }
            None => Vec::new(),
        }
    }

    /// Computes quote-to-account (USD) conversion rate and base-to-account conversion rate for a symbol.
    pub async fn usd_conversion_rates(
        &self,
        inst: &Instrument,
        ref_price: Decimal,
    ) -> (Decimal, Decimal) {
        if inst.quote_currency == "USD" {
            // XXXUSD: base_to_usd = price, quote_to_usd = 1
            (ref_price, Decimal::ONE)
        } else if inst.base_currency == "USD" {
            // USDXXX: base_to_usd = 1, quote_to_usd = 1 / price
            let q_to_usd = if ref_price > Decimal::ZERO {
                Decimal::ONE / ref_price
            } else {
                Decimal::ZERO
            };
            (Decimal::ONE, q_to_usd)
        } else {
            // Cross pair fallback using XXXUSD if available
            let base_usd = Symbol::new(format!("{}USD", inst.base_currency))
                .ok()
                .and_then(|s| {
                    self.aggregated
                        .try_read()
                        .ok()
                        .and_then(|m| m.get(&s).map(|q| q.bid))
                })
                .unwrap_or(Decimal::ONE);
            let quote_usd = Symbol::new(format!("{}USD", inst.quote_currency))
                .ok()
                .and_then(|s| {
                    self.aggregated
                        .try_read()
                        .ok()
                        .and_then(|m| m.get(&s).map(|q| q.bid))
                })
                .unwrap_or(Decimal::ONE);
            (base_usd, quote_usd)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_inst() -> Result<Instrument, forexpro_domain::DomainError> {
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

    #[tokio::test]
    async fn drops_crossed_quotes_and_aggregates_valid_ones(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inst = sample_inst()?;
        let agg = PriceAggregator::new(vec![inst.clone()], 2000);
        let crossed = RawQuote {
            symbol: inst.symbol.clone(),
            lp_id: "lp1".to_string(),
            bid: dec!(1.08500),
            ask: dec!(1.08490),
            ts: Utc::now(),
        };
        assert!(agg.ingest_quote(crossed).await.is_none());

        let valid = RawQuote {
            symbol: inst.symbol.clone(),
            lp_id: "lp1".to_string(),
            bid: dec!(1.08450),
            ask: dec!(1.08456),
            ts: Utc::now(),
        };
        let out = agg.ingest_quote(valid).await;
        assert!(out.is_some());
        if let Some(q) = out {
            assert_eq!(q.bid, dec!(1.08449));
            assert_eq!(q.ask, dec!(1.08457));
            assert_eq!(q.spread_points, 8);
            assert!(!q.stale);
        }
        Ok(())
    }

    #[tokio::test]
    async fn rejects_outliers_detects_stale_and_aggregates_multiple_lps(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let eurusd = sample_inst()?;
        let usdjpy = Instrument {
            symbol: Symbol::new("USDJPY")?,
            base_currency: "USD".to_string(),
            quote_currency: "JPY".to_string(),
            digits: 3,
            pip_size: dec!(0.01),
            contract_size: dec!(100000),
            min_lot: dec!(0.01),
            max_lot: dec!(50.00),
            lot_step: dec!(0.01),
            markup_points: 2,
            swap_long: dec!(0),
            swap_short: dec!(0),
            trading_enabled: true,
        };
        let agg = PriceAggregator::new(vec![eurusd.clone(), usdjpy.clone()], 1000);

        let lp1 = RawQuote {
            symbol: eurusd.symbol.clone(),
            lp_id: "lp1".to_string(),
            bid: dec!(1.08450),
            ask: dec!(1.08460),
            ts: Utc::now(),
        };
        let lp2 = RawQuote {
            symbol: eurusd.symbol.clone(),
            lp_id: "lp2".to_string(),
            bid: dec!(1.08453),
            ask: dec!(1.08458),
            ts: Utc::now(),
        };
        let _ = agg.ingest_quote(lp1).await;
        let best = agg
            .ingest_quote(lp2)
            .await
            .ok_or("missing aggregated quote")?;
        assert_eq!(best.best_bid_lp, "lp2");
        assert_eq!(best.best_ask_lp, "lp2");

        // Outlier >5% jump must be dropped
        let outlier = RawQuote {
            symbol: eurusd.symbol.clone(),
            lp_id: "lp2".to_string(),
            bid: dec!(1.20000),
            ask: dec!(1.20010),
            ts: Utc::now(),
        };
        assert!(agg.ingest_quote(outlier).await.is_none());

        // Stale quote (> max_age_ms) must be filtered out on ingest
        let stale_raw = RawQuote {
            symbol: usdjpy.symbol.clone(),
            lp_id: "lp1".to_string(),
            bid: dec!(153.400),
            ask: dec!(153.412),
            ts: Utc::now() - ChronoDuration::seconds(5),
        };
        assert!(agg.ingest_quote(stale_raw).await.is_none());

        // Fresh USDJPY quote computes 3-digit spread points cleanly
        let jpy_fresh = RawQuote {
            symbol: usdjpy.symbol.clone(),
            lp_id: "lp1".to_string(),
            bid: dec!(153.400),
            ask: dec!(153.412),
            ts: Utc::now(),
        };
        let jpy_agg = agg
            .ingest_quote(jpy_fresh)
            .await
            .ok_or("missing jpy quote")?;
        assert_eq!(jpy_agg.spread_points, 14);
        Ok(())
    }
}
