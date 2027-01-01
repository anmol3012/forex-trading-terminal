use chrono::Utc;
use forexpro_aggregator::PriceAggregator;
use forexpro_domain::{
    Account, AccountId, AccountStatus, Instrument, OrderType, RawQuote, RiskLimitsConfig, Side,
    Symbol, TimeInForce, TradingEnvironment, UserId,
};
use forexpro_lp_core::LiquidityProvider;
use forexpro_lp_sim::{SimulatorConfig, SimulatorLp};
use forexpro_oms::{OrderManagementSystem, SmartOrderRouter, SubmitOrderCommand};
use forexpro_risk::RiskEngine;
use rust_decimal_macros::dec;
use std::sync::Arc;
use std::time::Instant;

#[tokio::test]
#[ignore = "Run explicitly in release mode: cargo test --release -p forexpro-server --test perf_benchmark -- --ignored --nocapture"]
async fn measure_tick_throughput_and_internal_order_latency(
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

    let agg = Arc::new(PriceAggregator::new(vec![eurusd.clone()], 2000));

    // 1. Tick ingestion throughput benchmark (10,000 ticks)
    let tick_count = 10_000_usize;
    let tick_start = Instant::now();
    for i in 0..tick_count {
        let step = dec!(0.00001) * rust_decimal::Decimal::from((i % 10) as i64);
        let _ = agg
            .ingest_quote(RawQuote {
                symbol: eurusd.symbol.clone(),
                lp_id: "lp-bench".to_string(),
                bid: dec!(1.08450) + step,
                ask: dec!(1.08456) + step,
                ts: Utc::now(),
            })
            .await;
    }
    let tick_elapsed = tick_start.elapsed().as_secs_f64();
    let ticks_per_sec = (tick_count as f64) / tick_elapsed.max(0.000_001);
    println!(
        "Tick throughput: {ticks_per_sec:.1} ticks/sec ({tick_count} ticks in {tick_elapsed:.3}s)"
    );

    // 2. Internal OMS submit latency benchmark (200 sequential orders)
    let lp = Arc::new(SimulatorLp::new(SimulatorConfig {
        quote_interval_ms: 1000,
        fill_delay_ms: 5,
        ..Default::default()
    }));
    lp.connect().await?;
    lp.subscribe(std::slice::from_ref(&eurusd.symbol)).await?;

    let router = Arc::new(SmartOrderRouter::new(vec![lp.clone()]));
    router.mark_connected(lp.id(), true).await;

    let risk = Arc::new(RiskEngine::new(RiskLimitsConfig {
        global_kill_switch: false,
        max_total_exposure_lots: dec!(1000),
        max_price_deviation_points: 5000,
        max_orders_per_minute: 10_000,
        stale_quote_max_age_ms: 2000,
    }));
    let acc = Account {
        id: AccountId::new("acc_bench")?,
        user_id: UserId::new("usr_bench")?,
        environment: TradingEnvironment::Demo,
        currency: "USD".to_string(),
        balance: dec!(1_000_000.00),
        leverage: 100,
        margin_call_level: dec!(100),
        stop_out_level: dec!(50),
        status: AccountStatus::Active,
        created_at: Utc::now(),
    };
    let oms = Arc::new(OrderManagementSystem::new(agg, risk, router, vec![acc]));

    let mut latencies_us = Vec::with_capacity(200);
    for i in 0..200_u32 {
        let t0 = Instant::now();
        let _ = oms
            .submit_order(SubmitOrderCommand {
                account_id: "acc_bench".to_string(),
                idempotency_key: format!("bench-{i}"),
                symbol: eurusd.symbol.clone(),
                side: Side::Buy,
                order_type: OrderType::Market,
                time_in_force: TimeInForce::Gtc,
                volume: dec!(0.01),
                limit_price: None,
                stop_price: None,
                stop_loss: None,
                take_profit: None,
                max_slippage_points: Some(10),
            })
            .await?;
        latencies_us.push(t0.elapsed().as_micros());
    }
    latencies_us.sort_unstable();
    let p50 = latencies_us[latencies_us.len() / 2];
    let p95 = latencies_us[(latencies_us.len() * 95) / 100];
    let p99 = latencies_us[(latencies_us.len() * 99) / 100];
    println!("Internal OMS submit latency: p50={p50}us p95={p95}us p99={p99}us");
    Ok(())
}
