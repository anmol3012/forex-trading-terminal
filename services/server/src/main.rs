use forexpro_server::build_router;
use forexpro_server::config::{redact_database_url, AppConfig, LogFormat, StorageMode};
use forexpro_server::db::Database;
use forexpro_server::openapi::openapi_json_pretty;
use forexpro_server::state::AppState;
use metrics_exporter_prometheus::PrometheusBuilder;
use std::net::SocketAddr;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--dump-openapi") {
        let json = openapi_json_pretty()?;
        println!("{json}");
        return Ok(());
    }

    let cfg = AppConfig::from_env()?;

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    match cfg.log_format {
        LogFormat::Json => {
            tracing_subscriber::registry()
                .with(env_filter)
                .with(tracing_subscriber::fmt::layer().json())
                .init();
        }
        LogFormat::Pretty => {
            tracing_subscriber::registry()
                .with(env_filter)
                .with(tracing_subscriber::fmt::layer())
                .init();
        }
    }

    let db = match cfg.storage_mode {
        StorageMode::Postgres => {
            let db_url = cfg
                .database_url
                .as_deref()
                .ok_or("DATABASE_URL is required in postgres mode")?;
            let safe_url = redact_database_url(db_url);
            tracing::info!(database = %safe_url, "connecting to PostgreSQL/TimescaleDB");
            let database = Database::connect(db_url, cfg.db_max_connections).await?;
            database.run_migrations().await?;
            database.health_check().await?;
            tracing::info!("PostgreSQL migrations applied and connectivity verified");
            Some(database)
        }
        StorageMode::Memory => {
            tracing::info!("running in in-memory DEMO storage mode");
            None
        }
    };

    let prom_handle = PrometheusBuilder::new().install_recorder().ok();
    let state = AppState::bootstrap(&cfg, db, prom_handle).await;
    let app = build_router(state);

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    tracing::info!(%addr, environment = %cfg.trading_env, "ForexPro API server listening");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
