-- TimescaleDB Tick Data Hypertable
CREATE EXTENSION IF NOT EXISTS timescaledb;

CREATE TABLE IF NOT EXISTS ticks (
    ts          TIMESTAMPTZ NOT NULL,
    symbol      TEXT NOT NULL,
    lp_id       TEXT NOT NULL,
    bid         NUMERIC(24, 8) NOT NULL,
    ask         NUMERIC(24, 8) NOT NULL
);

SELECT create_hypertable('ticks', 'ts', if_not_exists => TRUE);

CREATE INDEX IF NOT EXISTS idx_ticks_symbol_ts ON ticks (symbol, ts DESC);
