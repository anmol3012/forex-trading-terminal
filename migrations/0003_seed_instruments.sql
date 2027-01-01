-- Seed default DEMO instruments idempotently
INSERT INTO instruments (
    symbol, base_currency, quote_currency, digits, pip_size,
    contract_size, min_lot, max_lot, lot_step, markup_points,
    swap_long, swap_short, trading_enabled
) VALUES
    ('EURUSD', 'EUR', 'USD', 5, 0.00010000, 100000.00, 0.0100, 50.0000, 0.0100, 2, -4.500000, 1.200000, TRUE),
    ('GBPUSD', 'GBP', 'USD', 5, 0.00010000, 100000.00, 0.0100, 50.0000, 0.0100, 3, -4.500000, 1.200000, TRUE),
    ('USDJPY', 'USD', 'JPY', 3, 0.01000000, 100000.00, 0.0100, 50.0000, 0.0100, 3, -4.500000, 1.200000, TRUE),
    ('USDCHF', 'USD', 'CHF', 5, 0.00010000, 100000.00, 0.0100, 50.0000, 0.0100, 3, -4.500000, 1.200000, TRUE),
    ('AUDUSD', 'AUD', 'USD', 5, 0.00010000, 100000.00, 0.0100, 50.0000, 0.0100, 3, -4.500000, 1.200000, TRUE),
    ('XAUUSD', 'XAU', 'USD', 2, 0.01000000,    100.00, 0.0100, 50.0000, 0.0100, 10, -4.500000, 1.200000, TRUE)
ON CONFLICT (symbol) DO NOTHING;
