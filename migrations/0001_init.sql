-- ForexPro Terminal Core Schema (PostgreSQL 16)
-- All monetary, price, and volume columns use NUMERIC(24, 8) (exact decimal, never float).

CREATE TABLE IF NOT EXISTS users (
    id              TEXT PRIMARY KEY,
    email           TEXT NOT NULL UNIQUE,
    password_hash   TEXT NOT NULL,
    role            TEXT NOT NULL DEFAULT 'trader', -- 'trader' | 'admin' | 'risk_officer'
    user_group      TEXT NOT NULL DEFAULT 'retail_demo',
    totp_secret     TEXT,
    totp_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    status          TEXT NOT NULL DEFAULT 'active', -- 'active' | 'suspended'
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS accounts (
    id                  TEXT PRIMARY KEY,
    user_id             TEXT NOT NULL REFERENCES users(id),
    environment         TEXT NOT NULL DEFAULT 'DEMO', -- 'DEMO' only for compliance gate
    currency            TEXT NOT NULL DEFAULT 'USD',
    balance             NUMERIC(24, 8) NOT NULL,
    leverage            INTEGER NOT NULL DEFAULT 100,
    margin_call_level   NUMERIC(10, 4) NOT NULL DEFAULT 100.0000, -- %
    stop_out_level      NUMERIC(10, 4) NOT NULL DEFAULT 50.0000,  -- %
    status              TEXT NOT NULL DEFAULT 'active',
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS devices (
    id              TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL REFERENCES users(id),
    device_name     TEXT NOT NULL,
    platform        TEXT NOT NULL, -- 'desktop' | 'web' | 'ios' | 'android'
    push_token      TEXT,
    refresh_hash    TEXT NOT NULL,
    last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked_at      TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS instruments (
    symbol          TEXT PRIMARY KEY,
    base_currency   TEXT NOT NULL,
    quote_currency  TEXT NOT NULL,
    digits          INTEGER NOT NULL,
    pip_size        NUMERIC(18, 8) NOT NULL,
    contract_size   NUMERIC(18, 2) NOT NULL DEFAULT 100000.00,
    min_lot         NUMERIC(18, 4) NOT NULL DEFAULT 0.0100,
    max_lot         NUMERIC(18, 4) NOT NULL DEFAULT 50.0000,
    lot_step        NUMERIC(18, 4) NOT NULL DEFAULT 0.0100,
    markup_points   INTEGER NOT NULL DEFAULT 0,
    swap_long       NUMERIC(18, 6) NOT NULL DEFAULT 0,
    swap_short      NUMERIC(18, 6) NOT NULL DEFAULT 0,
    trading_enabled BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE IF NOT EXISTS orders (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id),
    idempotency_key     TEXT NOT NULL,
    client_order_id     TEXT NOT NULL UNIQUE,
    symbol              TEXT NOT NULL REFERENCES instruments(symbol),
    side                TEXT NOT NULL, -- 'buy' | 'sell'
    order_type          TEXT NOT NULL, -- 'market' | 'limit' | 'stop' | 'stop_limit'
    time_in_force       TEXT NOT NULL, -- 'gtc' | 'ioc' | 'fok' | 'day'
    volume              NUMERIC(24, 8) NOT NULL,
    filled_volume       NUMERIC(24, 8) NOT NULL DEFAULT 0,
    limit_price         NUMERIC(24, 8),
    stop_price          NUMERIC(24, 8),
    stop_loss           NUMERIC(24, 8),
    take_profit         NUMERIC(24, 8),
    max_slippage_points INTEGER,
    avg_fill_price      NUMERIC(24, 8),
    status              TEXT NOT NULL, -- 'created' | 'sent' | 'accepted' | 'partially_filled' | 'filled' | 'rejected' | 'cancelled' | 'unknown'
    reject_reason       TEXT,
    lp_id               TEXT,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (account_id, idempotency_key)
);

CREATE TABLE IF NOT EXISTS executions (
    id              TEXT PRIMARY KEY,
    order_id        TEXT NOT NULL REFERENCES orders(id),
    account_id      TEXT NOT NULL REFERENCES accounts(id),
    lp_id           TEXT NOT NULL,
    lp_exec_id      TEXT NOT NULL,
    symbol          TEXT NOT NULL REFERENCES instruments(symbol),
    side            TEXT NOT NULL,
    volume          NUMERIC(24, 8) NOT NULL,
    price           NUMERIC(24, 8) NOT NULL,
    commission      NUMERIC(24, 8) NOT NULL DEFAULT 0,
    executed_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS positions (
    id              TEXT PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts(id),
    symbol          TEXT NOT NULL REFERENCES instruments(symbol),
    side            TEXT NOT NULL, -- 'buy' | 'sell'
    volume          NUMERIC(24, 8) NOT NULL,
    open_price      NUMERIC(24, 8) NOT NULL,
    stop_loss       NUMERIC(24, 8),
    take_profit     NUMERIC(24, 8),
    realized_pnl    NUMERIC(24, 8) NOT NULL DEFAULT 0,
    swap            NUMERIC(24, 8) NOT NULL DEFAULT 0,
    status          TEXT NOT NULL DEFAULT 'open', -- 'open' | 'closed'
    opened_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    closed_at       TIMESTAMPTZ,
    close_price     NUMERIC(24, 8)
);

-- Append-only financial ledger
CREATE TABLE IF NOT EXISTS ledger (
    id              BIGSERIAL PRIMARY KEY,
    account_id      TEXT NOT NULL REFERENCES accounts(id),
    entry_type      TEXT NOT NULL, -- 'deposit_demo' | 'realized_pnl' | 'commission' | 'swap'
    amount          NUMERIC(24, 8) NOT NULL,
    balance_after   NUMERIC(24, 8) NOT NULL,
    reference_id    TEXT,
    description     TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE OR REPLACE FUNCTION forbid_ledger_mutation()
RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION 'ledger table is append-only; UPDATE and DELETE are prohibited';
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS trg_ledger_immutable ON ledger;
CREATE TRIGGER trg_ledger_immutable
    BEFORE UPDATE OR DELETE ON ledger
    FOR EACH ROW EXECUTE FUNCTION forbid_ledger_mutation();

CREATE TABLE IF NOT EXISTS audit_log (
    id              BIGSERIAL PRIMARY KEY,
    actor_user_id   TEXT,
    action          TEXT NOT NULL,
    target_type     TEXT NOT NULL,
    target_id       TEXT,
    details_json    JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS fix_messages (
    id              BIGSERIAL PRIMARY KEY,
    lp_id           TEXT NOT NULL,
    session_type    TEXT NOT NULL, -- 'price' | 'trade'
    direction       TEXT NOT NULL, -- 'inbound' | 'outbound'
    msg_seq_num     BIGINT NOT NULL,
    msg_type        TEXT NOT NULL,
    raw_message     TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
