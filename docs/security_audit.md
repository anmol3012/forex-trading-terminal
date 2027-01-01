# Security Audit Report

**Audit Date:** 2026-12-17

## 1. Security Controls Verified in Source

| Control | Implementation | Evidence / File |
|---|---|---|
| Password Hashing | Argon2 (`Argon2::default()`) with per-user `SaltString::generate(&mut OsRng)` | [services/server/src/auth.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/auth.rs) |
| Secrets Hygiene | No static JWT secrets in Rust source. `postgres` mode requires env vars (`JWT_ACCESS_SECRET`, `JWT_REFRESH_SECRET` >= 16 chars); `memory` mode generates ephemeral 256-bit `OsRng` secrets | [services/server/src/config.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/config.rs) |
| Database Credential Protection | `redact_database_url` masks `user:password@` in logs & `Debug`; `AppError::database` returns generic `DATABASE_ERROR` without SQL/schema leakage | [services/server/src/config.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/config.rs), [error.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/error.rs) |
| SQL Injection Prevention | All SQLx queries use positional bind parameters (`$1..$N`); zero string-interpolated SQL | [services/server/src/db.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/db.rs) |
| Token Lifecycle & Session Isolation | Short-lived JWT access tokens, SHA-256-hashed rotating refresh tokens, server-side revocation on `POST /auth/logout` and `DELETE /sessions/{id}`, per-account WS event filtering | [services/server/src/auth.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/auth.rs), [ws.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/ws.rs) |
| Tauri Permissions & CSP | `capabilities/default.json` grants minimal `core:default`; `tauri.conf.json` enforces CSP `default-src 'self'` & restricted `connect-src` | [apps/terminal/src-tauri/capabilities/default.json](file:///c:/PROJECTS/ForexPro%20Terminal/apps/terminal/src-tauri/capabilities/default.json), [tauri.conf.json](file:///c:/PROJECTS/ForexPro%20Terminal/apps/terminal/src-tauri/tauri.conf.json) |
| Compliance Gate | `AppConfig::from_env()` rejects `TRADING_ENV != "DEMO"` (`ConfigError::ComplianceBlocked`) | [services/server/src/config.rs](file:///c:/PROJECTS/ForexPro%20Terminal/services/server/src/config.rs) |

## 2. Security Findings & Required Hardening

1. **Permissive CORS Policy (Medium — Demo Only):**
   - `services/server/src/lib.rs` configures `CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any)`.
   - *Recommendation:* Restrict `allow_origin` to explicit configured frontend/admin origins before any shared or staging deployment.
2. **Pre-filled Demo Credentials in Frontend Inputs (Low — Demo Only):**
   - `apps/terminal/src/components/LoginView.tsx` and `apps/admin/src/App.tsx` pre-populate demo email/password fields for convenience.
   - *Recommendation:* Remove default password literals from UI components prior to non-demo builds.
3. **Desktop Token Persistence (Low / M6 Scope):**
   - `apps/terminal/src-tauri/src/main.rs` holds `access_token` in process memory (`RwLock<Option<String>>`) rather than the OS keychain (`keyring`).
4. **Dependency Vulnerability Audit (`cargo audit` / `pnpm audit`):**
   - Not executed here (`cargo-audit` not installed; network disabled in sandbox). Run `cargo audit` and `pnpm audit` in CI before release.
