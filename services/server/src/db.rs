use chrono::{DateTime, Utc};
use forexpro_domain::{AuditLogEntry, Execution, Instrument, Order, Position};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    pub async fn connect(database_url: &str, max_connections: u32) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .connect(database_url)
            .await?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn run_migrations(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("../../migrations").run(&self.pool).await
    }

    pub async fn health_check(&self) -> Result<(), sqlx::Error> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub async fn upsert_instrument(&self, inst: &Instrument) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO instruments (
                symbol, base_currency, quote_currency, digits, pip_size,
                contract_size, min_lot, max_lot, lot_step, markup_points,
                swap_long, swap_short, trading_enabled
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
            ON CONFLICT (symbol) DO UPDATE SET
                markup_points = EXCLUDED.markup_points,
                max_lot = EXCLUDED.max_lot,
                trading_enabled = EXCLUDED.trading_enabled
            "#,
        )
        .bind(inst.symbol.as_str())
        .bind(&inst.base_currency)
        .bind(&inst.quote_currency)
        .bind(inst.digits as i32)
        .bind(inst.pip_size)
        .bind(inst.contract_size)
        .bind(inst.min_lot)
        .bind(inst.max_lot)
        .bind(inst.lot_step)
        .bind(inst.markup_points)
        .bind(inst.swap_long)
        .bind(inst.swap_short)
        .bind(inst.trading_enabled)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn insert_audit_log(&self, entry: &AuditLogEntry) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO audit_log (actor_user_id, action, target_type, target_id, details_json, created_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(entry.actor_user_id.as_ref().map(|id| id.as_str()))
        .bind(&entry.action)
        .bind(&entry.target_type)
        .bind(entry.target_id.as_deref())
        .bind(&entry.details_json)
        .bind(entry.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_order(&self, order: &Order) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO orders (
                id, account_id, idempotency_key, client_order_id, symbol,
                side, order_type, time_in_force, volume, filled_volume,
                limit_price, stop_price, stop_loss, take_profit,
                max_slippage_points, avg_fill_price, status, reject_reason,
                lp_id, created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, $5,
                $6, $7, $8, $9, $10,
                $11, $12, $13, $14,
                $15, $16, $17, $18,
                $19, $20, $21
            )
            ON CONFLICT (id) DO UPDATE SET
                filled_volume = EXCLUDED.filled_volume,
                limit_price = EXCLUDED.limit_price,
                stop_price = EXCLUDED.stop_price,
                stop_loss = EXCLUDED.stop_loss,
                take_profit = EXCLUDED.take_profit,
                avg_fill_price = EXCLUDED.avg_fill_price,
                status = EXCLUDED.status,
                reject_reason = EXCLUDED.reject_reason,
                lp_id = EXCLUDED.lp_id,
                updated_at = EXCLUDED.updated_at
            "#,
        )
        .bind(order.id.as_str())
        .bind(order.account_id.as_str())
        .bind(&order.idempotency_key)
        .bind(&order.client_order_id)
        .bind(order.symbol.as_str())
        .bind(order.side.to_string())
        .bind(order.order_type.to_string())
        .bind(order.time_in_force.to_string())
        .bind(order.volume)
        .bind(order.filled_volume)
        .bind(order.limit_price)
        .bind(order.stop_price)
        .bind(order.stop_loss)
        .bind(order.take_profit)
        .bind(order.max_slippage_points)
        .bind(order.avg_fill_price)
        .bind(order.status.to_string())
        .bind(order.reject_reason.as_deref())
        .bind(order.lp_id.as_deref())
        .bind(order.created_at)
        .bind(order.updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn insert_execution(&self, exec: &Execution) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO executions (
                id, order_id, account_id, lp_id, lp_exec_id,
                symbol, side, volume, price, commission, executed_at
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            ON CONFLICT (id) DO NOTHING
            "#,
        )
        .bind(exec.id.as_str())
        .bind(exec.order_id.as_str())
        .bind(exec.account_id.as_str())
        .bind(&exec.lp_id)
        .bind(&exec.lp_exec_id)
        .bind(exec.symbol.as_str())
        .bind(exec.side.to_string())
        .bind(exec.volume)
        .bind(exec.price)
        .bind(exec.commission)
        .bind(exec.executed_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_position(&self, pos: &Position) -> Result<(), sqlx::Error> {
        let status = match pos.status {
            forexpro_domain::PositionStatus::Open => "open",
            forexpro_domain::PositionStatus::Closed => "closed",
        };
        sqlx::query(
            r#"
            INSERT INTO positions (
                id, account_id, symbol, side, volume, open_price,
                stop_loss, take_profit, realized_pnl, swap, status,
                opened_at, closed_at, close_price
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
            ON CONFLICT (id) DO UPDATE SET
                volume = EXCLUDED.volume,
                stop_loss = EXCLUDED.stop_loss,
                take_profit = EXCLUDED.take_profit,
                realized_pnl = EXCLUDED.realized_pnl,
                swap = EXCLUDED.swap,
                status = EXCLUDED.status,
                closed_at = EXCLUDED.closed_at,
                close_price = EXCLUDED.close_price
            "#,
        )
        .bind(pos.id.as_str())
        .bind(pos.account_id.as_str())
        .bind(pos.symbol.as_str())
        .bind(pos.side.to_string())
        .bind(pos.volume)
        .bind(pos.open_price)
        .bind(pos.stop_loss)
        .bind(pos.take_profit)
        .bind(pos.realized_pnl)
        .bind(pos.swap)
        .bind(status)
        .bind(pos.opened_at)
        .bind(pos.closed_at)
        .bind(pos.close_price)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn insert_tick(
        &self,
        ts: DateTime<Utc>,
        symbol: &str,
        lp_id: &str,
        bid: rust_decimal::Decimal,
        ask: rust_decimal::Decimal,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO ticks (ts, symbol, lp_id, bid, ask) VALUES ($1, $2, $3, $4, $5)")
            .bind(ts)
            .bind(symbol)
            .bind(lp_id)
            .bind(bid)
            .bind(ask)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn append_ledger_entry(
        &self,
        entry: &forexpro_domain::LedgerEntry,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO ledger (account_id, entry_type, amount, balance_after, reference_id, description, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
        )
        .bind(entry.account_id.as_str())
        .bind(&entry.entry_type)
        .bind(entry.amount)
        .bind(entry.balance_after)
        .bind(entry.reference_id.as_deref())
        .bind(&entry.description)
        .bind(entry.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_account_balance(
        &self,
        account_id: &str,
        balance: rust_decimal::Decimal,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE accounts SET balance = $1 WHERE id = $2")
            .bind(balance)
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
