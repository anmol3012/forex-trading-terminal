use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{Duration, Utc};
use data_encoding::BASE32_NOPAD;
use forexpro_domain::{DeviceId, DeviceSession, User, UserId, UserRole};
use hmac::{Hmac, Mac};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tokio::sync::RwLock;
use uuid::Uuid;

type HmacSha1 = Hmac<Sha1>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessClaims {
    pub sub: String,
    pub email: String,
    pub role: String,
    pub account_id: String,
    pub session_id: String,
    pub exp: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChallengeClaims {
    pub sub: String,
    pub device_name: String,
    pub platform: String,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub access_secret: String,
    pub refresh_secret: String,
    pub access_ttl_secs: u64,
    pub refresh_ttl_secs: u64,
}

pub struct AuthService {
    config: AuthConfig,
    users_by_email: RwLock<HashMap<String, User>>,
    users_by_id: RwLock<HashMap<UserId, User>>,
    account_by_user: RwLock<HashMap<UserId, String>>,
    sessions: RwLock<HashMap<DeviceId, DeviceSession>>,
}

impl AuthService {
    pub fn new(config: AuthConfig) -> Self {
        let mut users_by_email = HashMap::new();
        let mut users_by_id = HashMap::new();
        let mut account_by_user = HashMap::new();
        let now = Utc::now();

        let seeded = [
            (
                "usr_trader_1",
                "trader@demo.forexpro.local",
                "DemoTrader#2026",
                UserRole::Trader,
                "retail_demo",
                None,
                false,
                "acc_demo_1",
            ),
            (
                "usr_trader_2fa",
                "trader2fa@demo.forexpro.local",
                "DemoTrader#2026",
                UserRole::Trader,
                "retail_demo",
                Some("JBSWY3DPEHPK3PXP".to_string()),
                true,
                "acc_demo_1",
            ),
            (
                "usr_admin_1",
                "admin@demo.forexpro.local",
                "DemoAdmin#2026",
                UserRole::Admin,
                "ops_admin",
                None,
                false,
                "acc_demo_1",
            ),
        ];

        for (uid, email, raw_pw, role, group, totp_secret, totp_enabled, acc_id) in seeded {
            let hash = Self::hash_password(raw_pw).unwrap_or_default();
            let typed_uid = UserId(uid.to_string());
            let user = User {
                id: typed_uid.clone(),
                email: email.to_string(),
                password_hash: hash,
                role,
                user_group: group.to_string(),
                totp_secret,
                totp_enabled,
                active: true,
                created_at: now,
            };
            users_by_email.insert(email.to_string(), user.clone());
            users_by_id.insert(typed_uid.clone(), user);
            account_by_user.insert(typed_uid, acc_id.to_string());
        }

        Self {
            config,
            users_by_email: RwLock::new(users_by_email),
            users_by_id: RwLock::new(users_by_id),
            account_by_user: RwLock::new(account_by_user),
            sessions: RwLock::new(HashMap::new()),
        }
    }

    pub fn config(&self) -> &AuthConfig {
        &self.config
    }

    pub fn hash_password(password: &str) -> Result<String, String> {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| e.to_string())
    }

    pub fn verify_password(password: &str, hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    pub fn hash_refresh_token(token: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(token.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Verifies an RFC 6238 6-digit TOTP code with +/- 1 step (30s) tolerance.
    pub fn verify_totp(secret_base32: &str, code: &str) -> bool {
        let Ok(secret) = BASE32_NOPAD.decode(secret_base32.trim().as_bytes()) else {
            return false;
        };
        let Ok(provided) = code.trim().parse::<u32>() else {
            return false;
        };
        let now_step = (Utc::now().timestamp() / 30) as u64;
        for offset in [-1_i64, 0, 1] {
            let step = (now_step as i64 + offset) as u64;
            let counter = step.to_be_bytes();
            let Ok(mut mac) = HmacSha1::new_from_slice(&secret) else {
                return false;
            };
            mac.update(&counter);
            let result = mac.finalize().into_bytes();
            let idx = (result[19] & 0x0f) as usize;
            let binary = ((u32::from(result[idx]) & 0x7f) << 24)
                | (u32::from(result[idx + 1]) << 16)
                | (u32::from(result[idx + 2]) << 8)
                | u32::from(result[idx + 3]);
            if binary % 1_000_000 == provided {
                return true;
            }
        }
        false
    }

    pub async fn authenticate_password(&self, email: &str, password: &str) -> Option<User> {
        let user = self
            .users_by_email
            .read()
            .await
            .get(&email.trim().to_ascii_lowercase())
            .cloned()?;
        if !user.active {
            return None;
        }
        if Self::verify_password(password, &user.password_hash) {
            Some(user)
        } else {
            None
        }
    }

    pub async fn register_user(
        &self,
        email: &str,
        password: &str,
    ) -> Result<(User, String), (&'static str, String)> {
        let norm_email = Self::normalize_and_validate_email(email)?;
        if password.len() < 8 || password.len() > 128 {
            return Err((
                "INVALID_PASSWORD",
                "Password must be between 8 and 128 characters".to_string(),
            ));
        }

        let hash = Self::hash_password(password)
            .map_err(|e| ("AUTH_ERROR", format!("Failed to hash password: {e}")))?;

        self.insert_trader_user(norm_email, hash).await
    }

    pub async fn find_or_create_oauth_user(
        &self,
        email: &str,
    ) -> Result<(User, String, bool), (&'static str, String)> {
        let norm_email = Self::normalize_and_validate_email(email)?;

        if let Some(existing) = self.users_by_email.read().await.get(&norm_email).cloned() {
            if !existing.active {
                return Err(("ACCOUNT_DISABLED", "User account is inactive".to_string()));
            }
            let acc = self
                .account_by_user
                .read()
                .await
                .get(&existing.id)
                .cloned()
                .unwrap_or_else(|| "acc_demo_1".to_string());
            return Ok((existing, acc, false));
        }

        let mut random_bytes = [0u8; 32];
        OsRng.fill_bytes(&mut random_bytes);
        let mut raw_secret = String::with_capacity(64);
        for b in random_bytes {
            use std::fmt::Write;
            let _ = write!(raw_secret, "{b:02x}");
        }
        let hash = Self::hash_password(&raw_secret).map_err(|e| {
            (
                "AUTH_ERROR",
                format!("Failed to provision user credentials: {e}"),
            )
        })?;

        let (user, acc_id) = self.insert_trader_user(norm_email, hash).await?;
        Ok((user, acc_id, true))
    }

    fn normalize_and_validate_email(email: &str) -> Result<String, (&'static str, String)> {
        let norm = email.trim().to_ascii_lowercase();
        let Some((local, domain)) = norm.split_once('@') else {
            return Err((
                "INVALID_EMAIL",
                "Please enter a valid email address".to_string(),
            ));
        };
        if norm.len() > 254
            || local.is_empty()
            || !domain.contains('.')
            || domain.starts_with('.')
            || domain.ends_with('.')
        {
            return Err((
                "INVALID_EMAIL",
                "Please enter a valid email address".to_string(),
            ));
        }
        Ok(norm)
    }

    async fn insert_trader_user(
        &self,
        norm_email: String,
        password_hash: String,
    ) -> Result<(User, String), (&'static str, String)> {
        let mut by_email = self.users_by_email.write().await;
        if by_email.contains_key(&norm_email) {
            return Err((
                "EMAIL_ALREADY_EXISTS",
                "An account with this email already exists".to_string(),
            ));
        }

        let uid = UserId(format!("usr_{}", Uuid::new_v4().simple()));
        let acc_id = format!("acc_{}", Uuid::new_v4().simple());
        let user = User {
            id: uid.clone(),
            email: norm_email.clone(),
            password_hash,
            role: UserRole::Trader,
            user_group: "retail_demo".to_string(),
            totp_secret: None,
            totp_enabled: false,
            active: true,
            created_at: Utc::now(),
        };

        by_email.insert(norm_email, user.clone());
        drop(by_email);

        self.users_by_id
            .write()
            .await
            .insert(uid.clone(), user.clone());
        self.account_by_user
            .write()
            .await
            .insert(uid, acc_id.clone());

        Ok((user, acc_id))
    }

    pub async fn get_user(&self, user_id: &str) -> Option<(User, String)> {
        let key = UserId(user_id.to_string());
        let user = self.users_by_id.read().await.get(&key).cloned()?;
        let acc = self
            .account_by_user
            .read()
            .await
            .get(&key)
            .cloned()
            .unwrap_or_else(|| "acc_demo_1".to_string());
        Some((user, acc))
    }

    pub fn issue_2fa_challenge(
        &self,
        user_id: &str,
        device_name: &str,
        platform: &str,
    ) -> Result<String, String> {
        let exp = (Utc::now() + Duration::seconds(300)).timestamp() as usize;
        let claims = ChallengeClaims {
            sub: user_id.to_string(),
            device_name: device_name.to_string(),
            platform: platform.to_string(),
            exp,
        };
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.config.refresh_secret.as_bytes()),
        )
        .map_err(|e| e.to_string())
    }

    pub fn decode_2fa_challenge(&self, token: &str) -> Result<ChallengeClaims, String> {
        decode::<ChallengeClaims>(
            token,
            &DecodingKey::from_secret(self.config.refresh_secret.as_bytes()),
            &Validation::default(),
        )
        .map(|d| d.claims)
        .map_err(|e| e.to_string())
    }

    pub async fn create_session_and_tokens(
        &self,
        user: &User,
        device_name: &str,
        platform: &str,
    ) -> Result<(String, String, String), String> {
        let session_id = format!("sess_{}", Uuid::new_v4().simple());
        let dev_id = DeviceId(session_id.clone());
        let refresh_token = format!("rt_{}_{}", session_id, Uuid::new_v4().simple());
        let now = Utc::now();

        let session = DeviceSession {
            id: dev_id.clone(),
            user_id: user.id.clone(),
            device_name: device_name.to_string(),
            platform: platform.to_string(),
            push_token: None,
            refresh_token_hash: Self::hash_refresh_token(&refresh_token),
            last_seen_at: now,
            revoked_at: None,
            created_at: now,
        };

        self.sessions.write().await.insert(dev_id, session);

        let account_id = self
            .account_by_user
            .read()
            .await
            .get(&user.id)
            .cloned()
            .unwrap_or_else(|| "acc_demo_1".to_string());
        let access_token = self.sign_access_token(user, &account_id, &session_id)?;
        Ok((access_token, refresh_token, session_id))
    }

    fn sign_access_token(
        &self,
        user: &User,
        account_id: &str,
        session_id: &str,
    ) -> Result<String, String> {
        let exp = (Utc::now() + Duration::seconds(self.config.access_ttl_secs as i64)).timestamp()
            as usize;
        let role_str = match user.role {
            UserRole::Trader => "trader",
            UserRole::Admin => "admin",
            UserRole::RiskOfficer => "risk_officer",
        };
        let claims = AccessClaims {
            sub: user.id.as_str().to_string(),
            email: user.email.clone(),
            role: role_str.to_string(),
            account_id: account_id.to_string(),
            session_id: session_id.to_string(),
            exp,
        };
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.config.access_secret.as_bytes()),
        )
        .map_err(|e| e.to_string())
    }

    pub async fn verify_access_token(&self, token: &str) -> Result<AccessClaims, String> {
        let data = decode::<AccessClaims>(
            token,
            &DecodingKey::from_secret(self.config.access_secret.as_bytes()),
            &Validation::default(),
        )
        .map_err(|e| e.to_string())?;

        let sess_key = DeviceId(data.claims.session_id.clone());
        let sess = self
            .sessions
            .read()
            .await
            .get(&sess_key)
            .cloned()
            .ok_or_else(|| "session not found".to_string())?;
        if sess.revoked_at.is_some() {
            return Err("session has been revoked".to_string());
        }
        Ok(data.claims)
    }

    pub async fn rotate_refresh_token(
        &self,
        refresh_token: &str,
    ) -> Result<(String, String), String> {
        let provided_hash = Self::hash_refresh_token(refresh_token);
        let mut sessions = self.sessions.write().await;
        let sess = sessions
            .values_mut()
            .find(|s| s.refresh_token_hash == provided_hash && s.revoked_at.is_none())
            .ok_or_else(|| "invalid or revoked refresh token".to_string())?;

        let new_refresh = format!("rt_{}_{}", sess.id, Uuid::new_v4().simple());
        sess.refresh_token_hash = Self::hash_refresh_token(&new_refresh);
        sess.last_seen_at = Utc::now();
        let user_id = sess.user_id.as_str().to_string();
        let session_id = sess.id.as_str().to_string();
        drop(sessions);

        let (user, account_id) = self
            .get_user(&user_id)
            .await
            .ok_or_else(|| "user not found".to_string())?;
        let access_token = self.sign_access_token(&user, &account_id, &session_id)?;
        Ok((access_token, new_refresh))
    }

    pub async fn list_sessions(&self, user_id: &str) -> Vec<DeviceSession> {
        let mut out: Vec<DeviceSession> = self
            .sessions
            .read()
            .await
            .values()
            .filter(|s| s.user_id.as_str() == user_id && s.revoked_at.is_none())
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        out
    }

    pub async fn revoke_session(&self, user_id: &str, session_id: &str) -> bool {
        let mut guard = self.sessions.write().await;
        let key = DeviceId(session_id.to_string());
        if let Some(s) = guard.get_mut(&key) {
            if s.user_id.as_str() == user_id {
                s.revoked_at = Some(Utc::now());
                return true;
            }
        }
        false
    }

    pub async fn register_push_token(
        &self,
        user_id: &str,
        device_id: &str,
        push_token: &str,
    ) -> bool {
        let mut guard = self.sessions.write().await;
        let key = DeviceId(device_id.to_string());
        if let Some(s) = guard.get_mut(&key) {
            if s.user_id.as_str() == user_id {
                s.push_token = Some(push_token.to_string());
                s.last_seen_at = Utc::now();
                return true;
            }
        }
        false
    }
}
