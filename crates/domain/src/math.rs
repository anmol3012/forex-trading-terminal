use crate::{DomainError, Instrument, Side};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

/// Computes point size (1/10th of a pip for 5-digit/3-digit FX quotes, or `10^-digits`).
pub fn point_size(digits: u32) -> Decimal {
    let mut step = Decimal::ONE;
    for _ in 0..digits {
        step /= dec!(10);
    }
    step
}

/// Applies symmetric markup in points to raw LP bid/ask quotes.
/// Bid is lowered by half markup (rounded down), Ask is raised by remaining markup.
pub fn apply_markup(
    raw_bid: Decimal,
    raw_ask: Decimal,
    digits: u32,
    markup_points: i32,
) -> Result<(Decimal, Decimal), DomainError> {
    if raw_bid <= Decimal::ZERO || raw_ask <= Decimal::ZERO {
        return Err(DomainError::InvalidPrice(
            "quote prices must be positive".to_string(),
        ));
    }
    let pt = point_size(digits);
    let total_points = Decimal::from(markup_points.max(0));
    let half = (total_points / dec!(2)).floor();
    let other_half = total_points - half;

    let bid_adj = half
        .checked_mul(pt)
        .ok_or(DomainError::ArithmeticOverflow("apply_markup_bid"))?;
    let ask_adj = other_half
        .checked_mul(pt)
        .ok_or(DomainError::ArithmeticOverflow("apply_markup_ask"))?;

    let bid = raw_bid
        .checked_sub(bid_adj)
        .ok_or(DomainError::ArithmeticOverflow("apply_markup_sub"))?
        .round_dp(digits);
    let ask = raw_ask
        .checked_add(ask_adj)
        .ok_or(DomainError::ArithmeticOverflow("apply_markup_add"))?
        .round_dp(digits);
    Ok((bid, ask))
}

/// Computes spread in integer points (`(ask - bid) / 10^-digits`).
pub fn spread_points(bid: Decimal, ask: Decimal, digits: u32) -> Result<i64, DomainError> {
    let pt = point_size(digits);
    if pt.is_zero() {
        return Err(DomainError::DivisionByZero("spread_points"));
    }
    let diff = ask
        .checked_sub(bid)
        .ok_or(DomainError::ArithmeticOverflow("spread_points"))?;
    let pts = (diff / pt).round();
    pts.to_i64()
        .ok_or(DomainError::ArithmeticOverflow("spread_points_i64"))
}

/// Calculates required margin in account currency (USD) for a given volume and execution price.
/// `conversion_to_account`: rate to convert base currency notional into account currency.
/// For pairs where base == USD (e.g. USDJPY), `conversion_to_account = 1`.
/// For pairs where quote == USD (e.g. EURUSD), `conversion_to_account = price`.
pub fn calculate_required_margin(
    instrument: &Instrument,
    volume_lots: Decimal,
    price: Decimal,
    leverage: u32,
    conversion_to_account: Decimal,
) -> Result<Decimal, DomainError> {
    if volume_lots <= Decimal::ZERO {
        return Err(DomainError::InvalidVolume(
            "volume must be positive".to_string(),
        ));
    }
    if price <= Decimal::ZERO || conversion_to_account <= Decimal::ZERO {
        return Err(DomainError::InvalidPrice(
            "price and conversion rate must be positive".to_string(),
        ));
    }
    if leverage == 0 {
        return Err(DomainError::DivisionByZero("leverage"));
    }

    let units = volume_lots
        .checked_mul(instrument.contract_size)
        .ok_or(DomainError::ArithmeticOverflow("margin_units"))?;
    let notional_account = units
        .checked_mul(conversion_to_account)
        .ok_or(DomainError::ArithmeticOverflow("margin_notional"))?;
    let margin = notional_account
        .checked_div(Decimal::from(leverage))
        .ok_or(DomainError::DivisionByZero("margin_leverage"))?;
    Ok(margin.round_dp(2))
}

/// Computes unrealized P&L in account currency (USD).
/// `quote_to_account`: 1 for `XXXUSD` pairs; `1 / current_mid_or_close_price` for `USDXXX` pairs.
pub fn calculate_unrealized_pnl(
    side: Side,
    volume_lots: Decimal,
    contract_size: Decimal,
    open_price: Decimal,
    mark_price: Decimal,
    quote_to_account: Decimal,
) -> Result<Decimal, DomainError> {
    let units = volume_lots
        .checked_mul(contract_size)
        .ok_or(DomainError::ArithmeticOverflow("pnl_units"))?;
    let diff = match side {
        Side::Buy => mark_price
            .checked_sub(open_price)
            .ok_or(DomainError::ArithmeticOverflow("pnl_buy_diff"))?,
        Side::Sell => open_price
            .checked_sub(mark_price)
            .ok_or(DomainError::ArithmeticOverflow("pnl_sell_diff"))?,
    };
    let pnl_quote = units
        .checked_mul(diff)
        .ok_or(DomainError::ArithmeticOverflow("pnl_quote"))?;
    let pnl_account = pnl_quote
        .checked_mul(quote_to_account)
        .ok_or(DomainError::ArithmeticOverflow("pnl_account"))?;
    Ok(pnl_account.round_dp(2))
}

pub fn calculate_realized_pnl(
    side: Side,
    closed_lots: Decimal,
    contract_size: Decimal,
    open_price: Decimal,
    close_price: Decimal,
    quote_to_account: Decimal,
) -> Result<Decimal, DomainError> {
    calculate_unrealized_pnl(
        side,
        closed_lots,
        contract_size,
        open_price,
        close_price,
        quote_to_account,
    )
}

/// Computes quote-currency pip value for 1 lot (`contract_size * pip_size`).
pub fn calculate_pip_value_quote(instrument: &Instrument) -> Result<Decimal, DomainError> {
    instrument
        .contract_size
        .checked_mul(instrument.pip_size)
        .ok_or(DomainError::ArithmeticOverflow("pip_value"))
}

/// Standard commission per side in USD ($3.50 per standard lot per side on demo ECN).
pub fn calculate_commission(volume_lots: Decimal) -> Result<Decimal, DomainError> {
    let comm = volume_lots
        .checked_mul(dec!(3.50))
        .ok_or(DomainError::ArithmeticOverflow("commission"))?;
    Ok(comm.round_dp(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Symbol;

    fn eurusd_instrument() -> Result<Instrument, DomainError> {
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
            markup_points: 4,
            swap_long: dec!(-4.5),
            swap_short: dec!(1.2),
            trading_enabled: true,
        })
    }

    #[test]
    fn margin_calculation_eurusd_100x() -> Result<(), DomainError> {
        let inst = eurusd_instrument()?;
        let margin =
            calculate_required_margin(&inst, dec!(0.10), dec!(1.08500), 100, dec!(1.08500))?;
        assert_eq!(margin, dec!(108.50));
        Ok(())
    }

    #[test]
    fn unrealized_pnl_buy_and_sell_exact_decimal() -> Result<(), DomainError> {
        let pnl_buy = calculate_unrealized_pnl(
            Side::Buy,
            dec!(0.10),
            dec!(100000),
            dec!(1.08400),
            dec!(1.08550),
            dec!(1.0),
        )?;
        assert_eq!(pnl_buy, dec!(15.00));

        let pnl_sell = calculate_unrealized_pnl(
            Side::Sell,
            dec!(0.20),
            dec!(100000),
            dec!(1.08500),
            dec!(1.08400),
            dec!(1.0),
        )?;
        assert_eq!(pnl_sell, dec!(20.00));
        Ok(())
    }

    #[test]
    fn markup_and_spread_points_work_accurately() -> Result<(), DomainError> {
        let (bid, ask) = apply_markup(dec!(1.08452), dec!(1.08456), 5, 4)?;
        assert_eq!(bid, dec!(1.08450));
        assert_eq!(ask, dec!(1.08458));
        assert_eq!(spread_points(bid, ask, 5)?, 8);
        Ok(())
    }

    #[test]
    fn realized_pnl_commission_and_usdjpy_margin() -> Result<(), DomainError> {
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
        // USD base -> conversion_to_account = 1.0; 1 lot at 100x = $1000 margin
        let margin = calculate_required_margin(&usdjpy, dec!(1.00), dec!(150.000), 100, dec!(1.0))?;
        assert_eq!(margin, dec!(1000.00));

        // Buy 1 lot at 150.000, close at 150.150 -> +15,000 JPY / 150.150 = $99.90
        let pnl = calculate_realized_pnl(
            Side::Buy,
            dec!(1.00),
            usdjpy.contract_size,
            dec!(150.000),
            dec!(150.150),
            Decimal::ONE / dec!(150.150),
        )?;
        assert_eq!(pnl, dec!(99.90));
        assert_eq!(calculate_commission(dec!(0.20))?, dec!(0.70));
        Ok(())
    }
}
