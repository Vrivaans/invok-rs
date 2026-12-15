use chrono::{DateTime, Duration, Utc};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

use crate::config::{AppConfig, CookieSecureMode};
use crate::crypto::{bcrypt_hash, bcrypt_verify};
use crate::db::models::{AdminCredential, PlanType};
use crate::error::AppError;
use crate::services::access_token::AccessTokenService;
use crate::services::email::ResendEmailService;
use crate::services::frontend_key::FrontendApiKeyService;
use crate::services::quota::QuotaService;
use crate::services::rate_limiter::IpRateLimiterService;
use crate::services::sandbox::SandboxService;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatusResponse {
    pub setup_complete: bool,
    pub locked: bool,
    pub locked_until: Option<DateTime<Utc>>,
    pub failed_attempts: i32,
    pub max_attempts: i32,
    pub plan_type: String,
    pub email_verified: bool,
    pub email_verification_required: bool,
    pub unverified_account_deadline: Option<DateTime<Utc>>,
    pub email: Option<String>,
    pub test_account: bool,
    pub sandbox_expires_at: Option<DateTime<Utc>>,
    pub executions_used: Option<i32>,
    pub executions_limit: Option<i32>,
    pub max_providers: Option<i64>,
    pub max_tools: Option<i64>,
    pub exports_disabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminAuthSessionResponse {
    pub valid: bool,
    pub profile: Option<AuthStatusResponse>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupRequest {
    pub username: Option<String>,
    pub password: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterResponse {
    pub bridge_token: String,
    pub message: String,
    pub email_verification_sent: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickTestResponse {
    pub username: String,
    pub bridge_token: String,
    pub plan_type: String,
    pub sandbox_expires_at: DateTime<Utc>,
    pub executions_limit: i32,
    pub max_providers: i64,
    pub max_tools: i64,
    pub message: String,
}

#[derive(Debug)]
pub enum LoginFailure {
    AccountLocked(DateTime<Utc>),
    InvalidCredentials { attempts_remaining: i32 },
    SandboxExpired,
    UnverifiedAccountExpired,
    InvalidState(String),
    Internal(String),
}

#[derive(Clone)]
pub struct AdminAuthService {
    db: PgPool,
    config: Arc<AppConfig>,
    quota: QuotaService,
    email: ResendEmailService,
    access_tokens: AccessTokenService,
    frontend_keys: FrontendApiKeyService,
    sandbox: SandboxService,
    rate_limiter: IpRateLimiterService,
}

impl AdminAuthService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: PgPool,
        config: Arc<AppConfig>,
        quota: QuotaService,
        email: ResendEmailService,
        access_tokens: AccessTokenService,
        frontend_keys: FrontendApiKeyService,
        sandbox: SandboxService,
        rate_limiter: IpRateLimiterService,
    ) -> Self {
        Self {
            db,
            config,
            quota,
            email,
            access_tokens,
            frontend_keys,
            sandbox,
            rate_limiter,
        }
    }

    pub fn is_email_verification_enforced(&self) -> bool {
        self.config.env.is_prod() || self.config.require_email_verification
    }

    pub fn should_use_secure_cookie(&self, is_https_request: bool) -> bool {
        if self.config.env.is_prod() {
            return true;
        }
        match self.config.cookie_secure {
            CookieSecureMode::True => true,
            CookieSecureMode::False => false,
            CookieSecureMode::Auto => is_https_request,
        }
    }

    pub fn is_unverified_account_expired(
        &self,
        admin: &AdminCredential,
        now: DateTime<Utc>,
    ) -> bool {
        if admin.email_verified {
            return false;
        }
        let window = Duration::hours(self.config.unverified_account_window_hours.max(1));
        now > admin.created_at + window
    }

    pub fn compute_session_expiry(
        &self,
        now: DateTime<Utc>,
        session_created_at: Option<DateTime<Utc>>,
    ) -> DateTime<Utc> {
        let sliding = now + Duration::minutes(self.config.session_timeout_minutes.max(1));
        if self.config.session_max_lifetime_hours > 0 {
            if let Some(created) = session_created_at {
                let abs_deadline =
                    created + Duration::hours(self.config.session_max_lifetime_hours);
                return sliding.min(abs_deadline);
            }
        }
        sliding
    }

    pub async fn get_status(
        &self,
        session_id: Option<&str>,
    ) -> Result<AuthStatusResponse, AppError> {
        let total_admins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_credentials")
            .fetch_one(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        let setup_complete = total_admins > 0;
        let email_verification_required = self.is_email_verification_enforced();

        if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(admin) = sqlx::query_as::<_, AdminCredential>(
                "SELECT * FROM admin_credentials WHERE session_id = $1 LIMIT 1",
            )
            .bind(sid)
            .fetch_optional(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
            {
                let now = Utc::now();
                let not_sliding_expired = admin
                    .session_expires_at
                    .map(|exp| now <= exp)
                    .unwrap_or(true);
                let not_abs_expired = if self.config.session_max_lifetime_hours > 0 {
                    admin
                        .session_created_at
                        .map(|c| now <= c + Duration::hours(self.config.session_max_lifetime_hours))
                        .unwrap_or(true)
                } else {
                    true
                };

                if not_sliding_expired
                    && not_abs_expired
                    && !self.quota.is_sandbox_expired(&admin, now)
                {
                    return Ok(self.profile_from_admin(&admin, setup_complete));
                }
            }
        }

        Ok(AuthStatusResponse {
            setup_complete,
            locked: false,
            locked_until: None,
            failed_attempts: 0,
            max_attempts: self.config.auth_max_failed_attempts,
            plan_type: PlanType::Free.as_str().to_string(),
            email_verified: false,
            email_verification_required,
            unverified_account_deadline: None,
            email: None,
            test_account: false,
            sandbox_expires_at: None,
            executions_used: None,
            executions_limit: None,
            max_providers: None,
            max_tools: None,
            exports_disabled: false,
        })
    }

    pub fn profile_from_admin(
        &self,
        admin: &AdminCredential,
        setup_complete: bool,
    ) -> AuthStatusResponse {
        let email_verification_required = self.is_email_verification_enforced();
        let snap = self.quota.get_quota_snapshot(admin);
        let unverified_deadline = if email_verification_required && !admin.email_verified {
            Some(
                admin.created_at
                    + Duration::hours(self.config.unverified_account_window_hours.max(1)),
            )
        } else {
            None
        };

        AuthStatusResponse {
            setup_complete,
            locked: false,
            locked_until: None,
            failed_attempts: 0,
            max_attempts: self.config.auth_max_failed_attempts,
            plan_type: admin.plan_type.clone(),
            email_verified: admin.email_verified,
            email_verification_required,
            unverified_account_deadline: unverified_deadline,
            email: admin.email.clone(),
            test_account: PlanType::from_db(&admin.plan_type) == PlanType::Test,
            sandbox_expires_at: snap.sandbox_expires_at,
            executions_used: Some(snap.executions_used),
            executions_limit: snap.executions_limit,
            max_providers: snap.max_providers,
            max_tools: snap.max_tools,
            exports_disabled: snap.exports_disabled,
        }
    }

    pub async fn refresh_session_if_valid(&self, session_id: &str) -> Option<AdminCredential> {
        let mut admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE session_id = $1 LIMIT 1",
        )
        .bind(session_id)
        .fetch_optional(&self.db)
        .await
        .ok()??;

        let now = Utc::now();
        let sliding_expired = admin
            .session_expires_at
            .map(|exp| now > exp)
            .unwrap_or(true);
        let abs_expired = self.config.session_max_lifetime_hours > 0
            && admin
                .session_created_at
                .map(|c| now > c + Duration::hours(self.config.session_max_lifetime_hours))
                .unwrap_or(false);

        if sliding_expired
            || abs_expired
            || self.quota.is_sandbox_expired(&admin, now)
            || self.is_unverified_account_expired(&admin, now)
        {
            let _ = sqlx::query(
                "UPDATE admin_credentials SET session_id = NULL, session_created_at = NULL, session_expires_at = NULL, updated_at = NOW() WHERE id = $1",
            )
            .bind(admin.id)
            .execute(&self.db)
            .await;
            return None;
        }

        let created_at = admin.session_created_at.unwrap_or(now);
        let new_exp = self.compute_session_expiry(now, Some(created_at));

        let _ = sqlx::query(
            "UPDATE admin_credentials SET session_created_at = $1, session_expires_at = $2, updated_at = NOW() WHERE id = $3",
        )
        .bind(created_at)
        .bind(new_exp)
        .bind(admin.id)
        .execute(&self.db)
        .await;

        admin.session_created_at = Some(created_at);
        admin.session_expires_at = Some(new_exp);
        Some(admin)
    }

    pub async fn tenant_may_use_bridge(&self, tenant_id: &str) -> bool {
        if tenant_id.trim().is_empty() {
            return false;
        }
        let Some(admin) = self
            .quota
            .find_admin_by_tenant(tenant_id)
            .await
            .ok()
            .flatten()
        else {
            return false;
        };
        let now = Utc::now();
        if self.quota.is_sandbox_expired(&admin, now) {
            return false;
        }
        if self.is_unverified_account_expired(&admin, now) {
            return false;
        }
        !self.is_email_verification_enforced() || admin.email_verified
    }

    pub fn try_acquire_register(&self, client_ip: &str) -> bool {
        self.rate_limiter.try_acquire_register(client_ip)
    }

    pub fn try_acquire_quick_test(&self, client_ip: &str) -> bool {
        self.rate_limiter.try_acquire_quick_test(client_ip)
    }

    pub async fn register(
        &self,
        req: SetupRequest,
    ) -> Result<(RegisterResponse, String, String), AppError> {
        let username = req
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::BadRequest("Username cannot be empty.".to_string()))?;

        let password = req.password.as_deref().unwrap_or("");
        if password.len() < 8 {
            return Err(AppError::BadRequest(
                "Password must be at least 8 characters.".to_string(),
            ));
        }

        let exists_user: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM admin_credentials WHERE username = $1")
                .bind(username)
                .fetch_one(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;
        if exists_user > 0 {
            return Err(AppError::BadRequest("Username already exists.".to_string()));
        }

        let email_raw = req
            .email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::BadRequest("Email cannot be empty.".to_string()))?;

        let normalized_email = email_raw.to_ascii_lowercase();
        let at_idx = normalized_email.rfind('@');
        if at_idx.is_none()
            || at_idx == Some(0)
            || at_idx == Some(normalized_email.len() - 1)
            || !normalized_email.contains('.')
        {
            return Err(AppError::BadRequest("Invalid email format.".to_string()));
        }

        let domain = &normalized_email[at_idx.unwrap() + 1..];
        if !self
            .config
            .allowed_email_domains
            .iter()
            .any(|d| d == domain)
        {
            return Err(AppError::BadRequest(format!(
                "Email provider '{domain}' is not allowed. Please use a standard provider (Gmail, Outlook, Yahoo, etc.)."
            )));
        }

        let exists_email: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM admin_credentials WHERE email = $1")
                .bind(&normalized_email)
                .fetch_one(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;
        if exists_email > 0 {
            return Err(AppError::BadRequest(
                "An account with this email already exists.".to_string(),
            ));
        }

        let tenant_id = Uuid::new_v4().to_string();
        let password_hash = bcrypt_hash(password).map_err(|e| AppError::Internal(e.to_string()))?;

        let code = generate_6_digit_code();
        let code_hash = bcrypt_hash(&code).map_err(|e| AppError::Internal(e.to_string()))?;
        let now = Utc::now();
        let code_exp = (now
            + Duration::hours(self.config.email_verification_code_ttl_hours.max(1)))
        .min(now + Duration::hours(self.config.unverified_account_window_hours.max(1)));
        let session_id = Uuid::new_v4().to_string();
        let session_exp = self.compute_session_expiry(now, Some(now));

        sqlx::query(
            r#"
            INSERT INTO admin_credentials (
                tenant_id, username, password_hash, email, email_verified,
                email_verification_code, email_verification_expiry, last_verification_sent_at,
                failed_login_attempts, first_login, plan_type,
                session_id, session_created_at, session_expires_at,
                created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, FALSE, $5, $6, $7, 0, TRUE, 'FREE', $8, $7, $9, $7, $7)
            "#,
        )
        .bind(&tenant_id)
        .bind(username)
        .bind(&password_hash)
        .bind(&normalized_email)
        .bind(&code_hash)
        .bind(code_exp)
        .bind(now)
        .bind(&session_id)
        .bind(session_exp)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        self.email
            .send_verification_code(&normalized_email, &code)
            .await;

        let bridge_token = self
            .access_tokens
            .generate_primary_token(&tenant_id)
            .await?;
        let frontend_key = self
            .frontend_keys
            .generate_key(&tenant_id, "Default UI Key")
            .await?;

        Ok((
            RegisterResponse {
                bridge_token,
                message: "Registration successful. Save the Invok Token securely; it will not be shown again.".to_string(),
                email_verification_sent: true,
            },
            session_id,
            frontend_key,
        ))
    }

    pub async fn quick_test(&self) -> Result<(QuickTestResponse, String, String), QuickTestError> {
        let cutoff = Utc::now() - Duration::hours(self.config.sandbox_ttl_hours.max(1));
        let active_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM admin_credentials WHERE plan_type = 'TEST' AND created_at >= $1",
        )
        .bind(cutoff)
        .fetch_one(&self.db)
        .await
        .map_err(|e| QuickTestError::Internal(e.to_string()))?;

        if active_count >= self.config.sandbox_max_active_tenants {
            return Err(QuickTestError::CapacityFull);
        }

        let mut username = String::new();
        for _ in 0..10 {
            let candidate = format!("test_{}", &Uuid::new_v4().simple().to_string()[..8]);
            let exists: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM admin_credentials WHERE username = $1")
                    .bind(&candidate)
                    .fetch_one(&self.db)
                    .await
                    .map_err(|e| QuickTestError::Internal(e.to_string()))?;
            if exists == 0 {
                username = candidate;
                break;
            }
        }
        if username.is_empty() {
            return Err(QuickTestError::Internal(
                "Could not allocate unique sandbox username".to_string(),
            ));
        }

        let tenant_id = Uuid::new_v4().to_string();
        let random_pw = Uuid::new_v4().to_string();
        let password_hash =
            bcrypt_hash(&random_pw).map_err(|e| QuickTestError::Internal(e.to_string()))?;
        let now = Utc::now();
        let session_id = Uuid::new_v4().to_string();
        let session_exp = self.compute_session_expiry(now, Some(now));
        let sandbox_expires_at = now + Duration::hours(self.config.sandbox_ttl_hours.max(1));

        sqlx::query(
            r#"
            INSERT INTO admin_credentials (
                tenant_id, username, password_hash, email, email_verified,
                failed_login_attempts, first_login, plan_type,
                session_id, session_created_at, session_expires_at,
                created_at, updated_at
            )
            VALUES ($1, $2, $3, NULL, TRUE, 0, FALSE, 'TEST', $4, $5, $6, $5, $5)
            "#,
        )
        .bind(&tenant_id)
        .bind(&username)
        .bind(&password_hash)
        .bind(&session_id)
        .bind(now)
        .bind(session_exp)
        .execute(&self.db)
        .await
        .map_err(|e| QuickTestError::Internal(e.to_string()))?;

        let bridge_token = self
            .access_tokens
            .generate_primary_token(&tenant_id)
            .await
            .map_err(|e| QuickTestError::Internal(e.to_string()))?;
        let frontend_key = self
            .frontend_keys
            .generate_key(&tenant_id, "Sandbox UI Key")
            .await
            .map_err(|e| QuickTestError::Internal(e.to_string()))?;

        self.sandbox
            .seed_sandbox(&tenant_id)
            .await
            .map_err(|e| QuickTestError::Internal(e.to_string()))?;

        Ok((
            QuickTestResponse {
                username,
                bridge_token,
                plan_type: "TEST".to_string(),
                sandbox_expires_at,
                executions_limit: self.config.quota_test_max_total_executions,
                max_providers: self.config.quota_test_max_providers,
                max_tools: self.config.quota_test_max_tools,
                message: "48h Sandbox created with Open-Meteo sample ready to test.".to_string(),
            },
            session_id,
            frontend_key,
        ))
    }

    pub async fn login(
        &self,
        username_raw: &str,
        password: &str,
    ) -> Result<(String, bool, Option<String>), LoginFailure> {
        let username = username_raw.trim();
        let mut admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE username = $1 LIMIT 1",
        )
        .bind(username)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| LoginFailure::Internal(e.to_string()))?
        .ok_or(LoginFailure::InvalidCredentials {
            attempts_remaining: self.config.auth_max_failed_attempts,
        })?;

        let now = Utc::now();
        if let Some(locked_until) = admin.locked_until {
            if now < locked_until {
                return Err(LoginFailure::AccountLocked(locked_until));
            }
        }

        if !bcrypt_verify(password, &admin.password_hash) {
            admin.failed_login_attempts += 1;
            let locked_until =
                if admin.failed_login_attempts >= self.config.auth_max_failed_attempts {
                    Some(now + Duration::minutes(self.config.auth_lockout_duration_minutes.max(1)))
                } else {
                    None
                };
            let _ = sqlx::query(
                "UPDATE admin_credentials SET failed_login_attempts = $1, locked_until = $2, updated_at = NOW() WHERE id = $3",
            )
            .bind(admin.failed_login_attempts)
            .bind(locked_until)
            .bind(admin.id)
            .execute(&self.db)
            .await;

            let remaining =
                (self.config.auth_max_failed_attempts - admin.failed_login_attempts).max(0);
            return Err(LoginFailure::InvalidCredentials {
                attempts_remaining: remaining,
            });
        }

        if self.quota.is_sandbox_expired(&admin, now) {
            return Err(LoginFailure::SandboxExpired);
        }

        if self.is_email_verification_enforced() && self.is_unverified_account_expired(&admin, now)
        {
            return Err(LoginFailure::UnverifiedAccountExpired);
        }

        let session_id = Uuid::new_v4().to_string();
        let session_exp = self.compute_session_expiry(now, Some(now));

        sqlx::query(
            r#"
            UPDATE admin_credentials
            SET failed_login_attempts = 0, locked_until = NULL,
                session_id = $1, session_created_at = $2, session_expires_at = $3, updated_at = NOW()
            WHERE id = $4
            "#,
        )
        .bind(&session_id)
        .bind(now)
        .bind(session_exp)
        .bind(admin.id)
        .execute(&self.db)
        .await
        .map_err(|e| LoginFailure::Internal(e.to_string()))?;

        let frontend_key = self
            .frontend_keys
            .rotate_session_ui_key(&admin.tenant_id)
            .await
            .ok();

        Ok((session_id, admin.first_login, frontend_key))
    }

    pub async fn request_verification_email(
        &self,
        username_raw: &str,
        password: &str,
    ) -> Result<String, LoginFailure> {
        let username = username_raw.trim();
        let admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE username = $1 LIMIT 1",
        )
        .bind(username)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| LoginFailure::Internal(e.to_string()))?
        .ok_or(LoginFailure::InvalidCredentials {
            attempts_remaining: self.config.auth_max_failed_attempts,
        })?;

        let now = Utc::now();
        if let Some(locked_until) = admin.locked_until {
            if now < locked_until {
                return Err(LoginFailure::AccountLocked(locked_until));
            }
        }

        if !bcrypt_verify(password, &admin.password_hash) {
            let attempts = admin.failed_login_attempts + 1;
            let locked_until = if attempts >= self.config.auth_max_failed_attempts {
                Some(now + Duration::minutes(self.config.auth_lockout_duration_minutes.max(1)))
            } else {
                None
            };
            let _ = sqlx::query(
                "UPDATE admin_credentials SET failed_login_attempts = $1, locked_until = $2, updated_at = NOW() WHERE id = $3",
            )
            .bind(attempts)
            .bind(locked_until)
            .bind(admin.id)
            .execute(&self.db)
            .await;

            return Err(LoginFailure::InvalidCredentials {
                attempts_remaining: (self.config.auth_max_failed_attempts - attempts).max(0),
            });
        }

        if admin.email_verified {
            return Err(LoginFailure::InvalidState(
                "Email is already verified. Log in with the normal login button.".to_string(),
            ));
        }
        if self.quota.is_sandbox_expired(&admin, now) {
            return Err(LoginFailure::SandboxExpired);
        }
        if self.is_email_verification_enforced() && self.is_unverified_account_expired(&admin, now)
        {
            return Err(LoginFailure::UnverifiedAccountExpired);
        }

        let session_id = Uuid::new_v4().to_string();
        let session_exp = self.compute_session_expiry(now, Some(now));
        let code = generate_6_digit_code();
        let code_hash = bcrypt_hash(&code).map_err(|e| LoginFailure::Internal(e.to_string()))?;
        let code_exp = (now
            + Duration::hours(self.config.email_verification_code_ttl_hours.max(1)))
        .min(
            admin.created_at + Duration::hours(self.config.unverified_account_window_hours.max(1)),
        );

        sqlx::query(
            r#"
            UPDATE admin_credentials
            SET failed_login_attempts = 0, locked_until = NULL,
                session_id = $1, session_created_at = $2, session_expires_at = $3,
                email_verification_code = $4, email_verification_expiry = $5,
                last_verification_sent_at = $2, updated_at = NOW()
            WHERE id = $6
            "#,
        )
        .bind(&session_id)
        .bind(now)
        .bind(session_exp)
        .bind(&code_hash)
        .bind(code_exp)
        .bind(admin.id)
        .execute(&self.db)
        .await
        .map_err(|e| LoginFailure::Internal(e.to_string()))?;

        if let Some(ref email_addr) = admin.email {
            self.email.send_verification_code(email_addr, &code).await;
        }

        Ok(session_id)
    }

    pub async fn logout(&self, session_id: Option<&str>) {
        if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = sqlx::query(
                "UPDATE admin_credentials SET session_id = NULL, session_created_at = NULL, session_expires_at = NULL, updated_at = NOW() WHERE session_id = $1",
            )
            .bind(sid)
            .execute(&self.db)
            .await;
        }
    }

    pub async fn verify_email(&self, session_id: &str, code: &str) -> Result<(), VerifyEmailError> {
        let admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE session_id = $1 LIMIT 1",
        )
        .bind(session_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| VerifyEmailError::Internal(e.to_string()))?
        .ok_or(VerifyEmailError::InvalidSession)?;

        let now = Utc::now();
        if self.is_unverified_account_expired(&admin, now) {
            return Err(VerifyEmailError::VerificationPeriodExpired);
        }
        if admin.email_verified {
            return Ok(());
        }

        let (Some(ref stored_hash), Some(exp)) = (
            admin.email_verification_code,
            admin.email_verification_expiry,
        ) else {
            return Err(VerifyEmailError::NoActiveCode);
        };

        if now > exp {
            return Err(VerifyEmailError::CodeExpired);
        }

        if !bcrypt_verify(code.trim(), stored_hash) {
            return Err(VerifyEmailError::InvalidCode);
        }

        sqlx::query(
            r#"
            UPDATE admin_credentials
            SET email_verified = TRUE, email_verification_code = NULL, email_verification_expiry = NULL, updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(admin.id)
        .execute(&self.db)
        .await
        .map_err(|e| VerifyEmailError::Internal(e.to_string()))?;

        Ok(())
    }

    pub async fn resend_verification(&self, session_id: &str) -> Result<(), ResendError> {
        let admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE session_id = $1 LIMIT 1",
        )
        .bind(session_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| ResendError::Internal(e.to_string()))?
        .ok_or(ResendError::InvalidSession)?;

        let now = Utc::now();
        if self.is_unverified_account_expired(&admin, now) {
            return Err(ResendError::VerificationPeriodExpired);
        }
        if admin.email_verified {
            return Err(ResendError::AlreadyVerified);
        }
        let Some(ref email_addr) = admin.email else {
            return Err(ResendError::NoEmail);
        };
        if let Some(last_sent) = admin.last_verification_sent_at {
            if now < last_sent + Duration::seconds(60) {
                return Err(ResendError::RateLimited);
            }
        }

        let code = generate_6_digit_code();
        let code_hash = bcrypt_hash(&code).map_err(|e| ResendError::Internal(e.to_string()))?;
        let code_exp = (now
            + Duration::hours(self.config.email_verification_code_ttl_hours.max(1)))
        .min(
            admin.created_at + Duration::hours(self.config.unverified_account_window_hours.max(1)),
        );

        sqlx::query(
            r#"
            UPDATE admin_credentials
            SET email_verification_code = $1, email_verification_expiry = $2, last_verification_sent_at = $3, updated_at = NOW()
            WHERE id = $4
            "#,
        )
        .bind(&code_hash)
        .bind(code_exp)
        .bind(now)
        .bind(admin.id)
        .execute(&self.db)
        .await
        .map_err(|e| ResendError::Internal(e.to_string()))?;

        self.email.send_verification_code(email_addr, &code).await;
        Ok(())
    }

    pub async fn forgot_password(&self, email_raw: &str) {
        let normalized = email_raw.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return;
        }
        let Ok(Some(admin)) = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE email = $1 LIMIT 1",
        )
        .bind(&normalized)
        .fetch_optional(&self.db)
        .await
        else {
            return;
        };

        let now = Utc::now();
        if let Some(exp) = admin.password_reset_expiry {
            if now < exp - Duration::minutes(25) {
                return;
            }
        }

        let raw_token = Uuid::new_v4().to_string();
        let exp = now + Duration::minutes(30);
        if sqlx::query(
            "UPDATE admin_credentials SET password_reset_token = $1, password_reset_expiry = $2, updated_at = NOW() WHERE id = $3",
        )
        .bind(&raw_token)
        .bind(exp)
        .bind(admin.id)
        .execute(&self.db)
        .await
        .is_ok()
        {
            self.email.send_password_reset(&normalized, &raw_token).await;
        }
    }

    pub async fn reset_password(
        &self,
        token: &str,
        new_password: &str,
    ) -> Result<(), ResetPasswordError> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(ResetPasswordError::InvalidToken);
        }
        if new_password.len() < 8 {
            return Err(ResetPasswordError::PasswordTooShort);
        }

        let admin = sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE password_reset_token = $1 LIMIT 1",
        )
        .bind(trimmed)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| ResetPasswordError::Internal(e.to_string()))?
        .ok_or(ResetPasswordError::InvalidToken)?;

        let now = Utc::now();
        if admin.password_reset_expiry.map(|e| now > e).unwrap_or(true) {
            let _ = sqlx::query(
                "UPDATE admin_credentials SET password_reset_token = NULL, password_reset_expiry = NULL, updated_at = NOW() WHERE id = $1",
            )
            .bind(admin.id)
            .execute(&self.db)
            .await;
            return Err(ResetPasswordError::TokenExpired);
        }

        let pw_hash =
            bcrypt_hash(new_password).map_err(|e| ResetPasswordError::Internal(e.to_string()))?;

        sqlx::query(
            r#"
            UPDATE admin_credentials
            SET password_hash = $1, password_reset_token = NULL, password_reset_expiry = NULL,
                failed_login_attempts = 0, locked_until = NULL, updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(&pw_hash)
        .bind(admin.id)
        .execute(&self.db)
        .await
        .map_err(|e| ResetPasswordError::Internal(e.to_string()))?;

        Ok(())
    }

    pub async fn complete_onboarding(&self, session_id: &str) -> Result<(), AppError> {
        sqlx::query(
            "UPDATE admin_credentials SET first_login = FALSE, updated_at = NOW() WHERE session_id = $1",
        )
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;
        Ok(())
    }
}

pub enum QuickTestError {
    CapacityFull,
    Internal(String),
}

pub enum VerifyEmailError {
    InvalidSession,
    VerificationPeriodExpired,
    NoActiveCode,
    CodeExpired,
    InvalidCode,
    Internal(String),
}

pub enum ResendError {
    InvalidSession,
    VerificationPeriodExpired,
    AlreadyVerified,
    NoEmail,
    RateLimited,
    Internal(String),
}

pub enum ResetPasswordError {
    InvalidToken,
    PasswordTooShort,
    TokenExpired,
    Internal(String),
}

fn generate_6_digit_code() -> String {
    let n: u32 = rand::thread_rng().gen_range(0..1_000_000);
    format!("{n:06}")
}
