use rand::rngs::OsRng;
use rand::RngCore;
use std::fmt;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    Memory,
    Postgres,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Pretty,
    Json,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("missing required environment variable: {0}")]
    MissingVar(&'static str),

    #[error("invalid value for {var}: {reason}")]
    InvalidVar { var: &'static str, reason: String },

    #[error("compliance gate violation: TRADING_ENV='{0}' is blocked; only DEMO is permitted")]
    ComplianceBlocked(String),
}

#[derive(Clone)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub storage_mode: StorageMode,
    pub database_url: Option<String>,
    pub db_max_connections: u32,
    pub jwt_access_secret: String,
    pub jwt_refresh_secret: String,
    pub access_token_ttl_secs: u64,
    pub refresh_token_ttl_secs: u64,
    pub trading_env: String,
    pub log_format: LogFormat,
    pub lp_sim_quote_interval_ms: u64,
    pub lp_sim_fill_delay_ms: u64,
    pub stale_quote_max_age_ms: i64,
    pub rate_limit_orders_per_min: u32,
    pub google_client_id: Option<String>,
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("storage_mode", &self.storage_mode)
            .field(
                "database_url",
                &self.database_url.as_deref().map(redact_database_url),
            )
            .field("db_max_connections", &self.db_max_connections)
            .field("jwt_access_secret", &"[REDACTED]")
            .field("jwt_refresh_secret", &"[REDACTED]")
            .field("access_token_ttl_secs", &self.access_token_ttl_secs)
            .field("refresh_token_ttl_secs", &self.refresh_token_ttl_secs)
            .field("trading_env", &self.trading_env)
            .field("log_format", &self.log_format)
            .field("google_oauth_enabled", &self.google_client_id.is_some())
            .finish()
    }
}

impl AppConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        let host = std::env::var("SERVER_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let port = match std::env::var("SERVER_PORT") {
            Ok(raw) => raw.parse::<u16>().map_err(|_| ConfigError::InvalidVar {
                var: "SERVER_PORT",
                reason: format!("'{raw}' is not a valid port"),
            })?,
            Err(_) => 8080,
        };

        let storage_mode = match std::env::var("STORAGE_MODE")
            .unwrap_or_else(|_| "memory".to_string())
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "memory" => StorageMode::Memory,
            "postgres" => StorageMode::Postgres,
            other => {
                return Err(ConfigError::InvalidVar {
                    var: "STORAGE_MODE",
                    reason: format!("expected 'memory' or 'postgres', got '{other}'"),
                })
            }
        };

        let database_url = match storage_mode {
            StorageMode::Postgres => {
                let url = std::env::var("DATABASE_URL")
                    .map_err(|_| ConfigError::MissingVar("DATABASE_URL"))?;
                if url.trim().is_empty() {
                    return Err(ConfigError::MissingVar("DATABASE_URL"));
                }
                Some(url)
            }
            StorageMode::Memory => std::env::var("DATABASE_URL").ok().filter(|s| !s.is_empty()),
        };

        let trading_env = std::env::var("TRADING_ENV")
            .unwrap_or_else(|_| "DEMO".to_string())
            .trim()
            .to_ascii_uppercase();
        if trading_env != "DEMO" {
            return Err(ConfigError::ComplianceBlocked(trading_env));
        }

        let jwt_access_secret = Self::load_or_ephemeral_secret("JWT_ACCESS_SECRET", storage_mode)?;
        let jwt_refresh_secret =
            Self::load_or_ephemeral_secret("JWT_REFRESH_SECRET", storage_mode)?;

        let log_format = match std::env::var("LOG_FORMAT")
            .unwrap_or_else(|_| "pretty".to_string())
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "json" => LogFormat::Json,
            _ => LogFormat::Pretty,
        };

        Ok(Self {
            host,
            port,
            storage_mode,
            database_url,
            db_max_connections: parse_u32_env("DB_MAX_CONNECTIONS", 10),
            jwt_access_secret,
            jwt_refresh_secret,
            access_token_ttl_secs: parse_u64_env("ACCESS_TOKEN_TTL_SECS", 900),
            refresh_token_ttl_secs: parse_u64_env("REFRESH_TOKEN_TTL_SECS", 604_800),
            trading_env,
            log_format,
            lp_sim_quote_interval_ms: parse_u64_env("LP_SIM_QUOTE_INTERVAL_MS", 150),
            lp_sim_fill_delay_ms: parse_u64_env("LP_SIM_FILL_DELAY_MS", 25),
            stale_quote_max_age_ms: parse_u64_env("STALE_QUOTE_MAX_AGE_MS", 2000) as i64,
            rate_limit_orders_per_min: parse_u32_env("RATE_LIMIT_ORDERS_PER_MIN", 120),
            google_client_id: std::env::var("GOOGLE_CLIENT_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        })
    }

    fn load_or_ephemeral_secret(
        var: &'static str,
        storage_mode: StorageMode,
    ) -> Result<String, ConfigError> {
        match std::env::var(var) {
            Ok(val) if val.trim().len() >= 16 => Ok(val),
            Ok(_) => Err(ConfigError::InvalidVar {
                var,
                reason: "secret must be at least 16 characters".to_string(),
            }),
            Err(_) => {
                if storage_mode == StorageMode::Postgres {
                    return Err(ConfigError::MissingVar(var));
                }
                // Generate an ephemeral per-process CSPRNG secret for local in-memory DEMO mode;
                // never hardcode static secrets in source code.
                let mut bytes = [0u8; 32];
                OsRng.fill_bytes(&mut bytes);
                let mut hex = String::with_capacity(64);
                for b in bytes {
                    use std::fmt::Write;
                    let _ = write!(hex, "{b:02x}");
                }
                Ok(hex)
            }
        }
    }
}

fn parse_u32_env(var: &str, default: u32) -> u32 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn parse_u64_env(var: &str, default: u64) -> u64 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Redacts userinfo credentials (`user:password@`) from PostgreSQL URLs before logging.
pub fn redact_database_url(raw: &str) -> String {
    let Some(scheme_idx) = raw.find("://") else {
        return "[REDACTED_URL]".to_string();
    };
    let rest = &raw[scheme_idx + 3..];
    if let Some(at_idx) = rest.find('@') {
        format!("{}://***:***{}", &raw[..scheme_idx], &rest[at_idx..])
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_database_credentials_completely() {
        let redacted =
            redact_database_url("postgres://forexpro:super_secret_pw@db.internal:5432/forexpro");
        assert!(!redacted.contains("super_secret_pw"));
        assert!(!redacted.contains("forexpro:"));
        assert_eq!(redacted, "postgres://***:***@db.internal:5432/forexpro");
    }

    #[test]
    fn ephemeral_secret_is_random_and_long() -> Result<(), ConfigError> {
        let s1 = AppConfig::load_or_ephemeral_secret("UNSET_TEST_SECRET_1", StorageMode::Memory)?;
        let s2 = AppConfig::load_or_ephemeral_secret("UNSET_TEST_SECRET_2", StorageMode::Memory)?;
        assert_eq!(s1.len(), 64);
        assert_ne!(s1, s2);
        assert!(
            AppConfig::load_or_ephemeral_secret("UNSET_TEST_SECRET_3", StorageMode::Postgres)
                .is_err()
        );
        Ok(())
    }
}
