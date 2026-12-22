use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;
use std::sync::Arc;

use crate::config::AppConfig;
use crate::db::models::{AdminCredential, PlanType};
use crate::error::AppError;

#[derive(Debug, Clone)]
pub struct QuotaSnapshot {
    pub executions_used: i32,
    pub executions_limit: Option<i32>,
    pub max_providers: Option<i64>,
    pub max_tools: Option<i64>,
    pub exports_disabled: bool,
    pub sandbox_expires_at: Option<DateTime<Utc>>,
}

#[derive(Clone)]
pub struct QuotaService {
    db: PgPool,
    config: Arc<AppConfig>,
}

impl QuotaService {
    pub fn new(db: PgPool, config: Arc<AppConfig>) -> Self {
        Self { db, config }
    }

    pub async fn find_admin_by_tenant(
        &self,
        tenant_id: &str,
    ) -> Result<Option<AdminCredential>, AppError> {
        sqlx::query_as::<_, AdminCredential>(
            "SELECT * FROM admin_credentials WHERE tenant_id = $1 LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)
    }

    pub async fn check_provider_quota(
        &self,
        tenant_id: &str,
        additional: i64,
    ) -> Result<(), AppError> {
        let Some(admin) = self.find_admin_by_tenant(tenant_id).await? else {
            return Ok(());
        };
        let plan = PlanType::from_db(&admin.plan_type);
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM api_providers WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;

        match plan {
            PlanType::Test => {
                if !crate::security_policy::check_quota_within_limit(
                    count,
                    additional,
                    self.config.quota_test_max_providers,
                ) {
                    return Err(AppError::QuotaExceeded(format!(
                        "48h Sandbox is limited to {} API Providers (1 preloaded + 1 custom). Register an account on this Invok instance to remove sandbox limits.",
                        self.config.quota_test_max_providers
                    )));
                }
            }
            PlanType::Free => {
                if !crate::security_policy::check_quota_within_limit(
                    count,
                    additional,
                    self.config.quota_free_max_providers,
                ) {
                    return Err(AppError::QuotaExceeded(format!(
                        "Instance limit reached ({} API Providers). Increase INVOK_QUOTA_FREE_MAX_PROVIDERS in server configuration.",
                        self.config.quota_free_max_providers
                    )));
                }
            }
            PlanType::Pro | PlanType::Enterprise => {}
        }
        Ok(())
    }

    pub async fn check_tool_quota(&self, tenant_id: &str, additional: i64) -> Result<(), AppError> {
        let Some(admin) = self.find_admin_by_tenant(tenant_id).await? else {
            return Ok(());
        };
        let plan = PlanType::from_db(&admin.plan_type);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM api_tools WHERE tenant_id = $1")
            .bind(tenant_id)
            .fetch_one(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;

        match plan {
            PlanType::Test => {
                if !crate::security_policy::check_quota_within_limit(
                    count,
                    additional,
                    self.config.quota_test_max_tools,
                ) {
                    return Err(AppError::QuotaExceeded(format!(
                        "48h Sandbox is limited to {} API Tools. Register an account on this Invok instance to remove sandbox limits.",
                        self.config.quota_test_max_tools
                    )));
                }
            }
            PlanType::Free => {
                if !crate::security_policy::check_quota_within_limit(
                    count,
                    additional,
                    self.config.quota_free_max_tools,
                ) {
                    return Err(AppError::QuotaExceeded(format!(
                        "Instance limit reached ({} API Tools). Increase INVOK_QUOTA_FREE_MAX_TOOLS in server configuration.",
                        self.config.quota_free_max_tools
                    )));
                }
            }
            PlanType::Pro | PlanType::Enterprise => {}
        }
        Ok(())
    }

    pub async fn check_and_consume_execution_quota(&self, tenant_id: &str) -> Result<(), AppError> {
        let Some(admin) = self.find_admin_by_tenant(tenant_id).await? else {
            return Ok(());
        };
        let plan = PlanType::from_db(&admin.plan_type);
        let now = Utc::now();
        let current_month = now.format("%Y-%m").to_string();

        match plan {
            PlanType::Test => {
                if self.is_sandbox_expired(&admin, now) {
                    return Err(AppError::QuotaExceeded(
                        "Your 48h Sandbox has expired. Register an account on this Invok instance to continue.".to_string(),
                    ));
                }
                let res = sqlx::query(
                    r#"
                    UPDATE admin_credentials
                    SET total_executions_used = total_executions_used + 1,
                        monthly_executions_used = CASE WHEN usage_period_month = $2 THEN monthly_executions_used + 1 ELSE 1 END,
                        usage_period_month = $2,
                        updated_at = NOW()
                    WHERE tenant_id = $1 AND total_executions_used < $3
                    "#,
                )
                .bind(tenant_id)
                .bind(&current_month)
                .bind(self.config.quota_test_max_total_executions)
                .execute(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;

                if res.rows_affected() == 0 {
                    return Err(AppError::QuotaExceeded(format!(
                        "48h Sandbox execution limit reached ({} total executions). Register an account on this Invok instance to remove sandbox limits.",
                        self.config.quota_test_max_total_executions
                    )));
                }
            }
            PlanType::Free => {
                if self.config.quota_free_max_monthly_executions <= 0 {
                    sqlx::query(
                        r#"
                        UPDATE admin_credentials
                        SET monthly_executions_used = CASE WHEN usage_period_month = $2 THEN monthly_executions_used + 1 ELSE 1 END,
                            usage_period_month = $2,
                            total_executions_used = total_executions_used + 1,
                            updated_at = NOW()
                        WHERE tenant_id = $1
                        "#,
                    )
                    .bind(tenant_id)
                    .bind(&current_month)
                    .execute(&self.db)
                    .await
                    .map_err(AppError::from_sqlx)?;
                } else {
                    let res = sqlx::query(
                        r#"
                        UPDATE admin_credentials
                        SET monthly_executions_used = CASE WHEN usage_period_month = $2 THEN monthly_executions_used + 1 ELSE 1 END,
                            usage_period_month = $2,
                            total_executions_used = total_executions_used + 1,
                            updated_at = NOW()
                        WHERE tenant_id = $1
                          AND (usage_period_month IS DISTINCT FROM $2 OR monthly_executions_used < $3)
                        "#,
                    )
                    .bind(tenant_id)
                    .bind(&current_month)
                    .bind(self.config.quota_free_max_monthly_executions)
                    .execute(&self.db)
                    .await
                    .map_err(AppError::from_sqlx)?;

                    if res.rows_affected() == 0 {
                        return Err(AppError::QuotaExceeded(format!(
                            "Monthly execution limit reached ({} executions per month). Adjust INVOK_QUOTA_FREE_MAX_MONTHLY_EXECUTIONS in server configuration.",
                            self.config.quota_free_max_monthly_executions
                        )));
                    }
                }
            }
            PlanType::Pro | PlanType::Enterprise => {
                sqlx::query(
                    r#"
                    UPDATE admin_credentials
                    SET monthly_executions_used = CASE WHEN usage_period_month = $2 THEN monthly_executions_used + 1 ELSE 1 END,
                        usage_period_month = $2,
                        total_executions_used = total_executions_used + 1,
                        updated_at = NOW()
                    WHERE tenant_id = $1
                    "#,
                )
                .bind(tenant_id)
                .bind(&current_month)
                .execute(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;
            }
        }
        Ok(())
    }

    pub async fn check_export_allowed(&self, tenant_id: &str) -> Result<(), AppError> {
        let Some(admin) = self.find_admin_by_tenant(tenant_id).await? else {
            return Ok(());
        };
        if PlanType::from_db(&admin.plan_type) == PlanType::Test {
            return Err(AppError::QuotaExceeded(
                "Exports and OpenAPI specs are disabled in 48h Sandbox mode. Register an account on this Invok instance to remove sandbox limits.".to_string(),
            ));
        }
        Ok(())
    }

    pub fn is_sandbox_expired(&self, admin: &AdminCredential, now: DateTime<Utc>) -> bool {
        if PlanType::from_db(&admin.plan_type) != PlanType::Test {
            return false;
        }
        let ttl = Duration::hours(self.config.sandbox_ttl_hours.max(1));
        now > admin.created_at + ttl
    }

    pub fn get_quota_snapshot(&self, admin: &AdminCredential) -> QuotaSnapshot {
        let plan = PlanType::from_db(&admin.plan_type);
        let current_month = Utc::now().format("%Y-%m").to_string();
        let monthly_used = if admin.usage_period_month.as_deref() == Some(current_month.as_str()) {
            admin.monthly_executions_used
        } else {
            0
        };

        match plan {
            PlanType::Test => {
                let ttl = Duration::hours(self.config.sandbox_ttl_hours.max(1));
                QuotaSnapshot {
                    executions_used: admin.total_executions_used,
                    executions_limit: Some(self.config.quota_test_max_total_executions),
                    max_providers: Some(self.config.quota_test_max_providers),
                    max_tools: Some(self.config.quota_test_max_tools),
                    exports_disabled: true,
                    sandbox_expires_at: Some(admin.created_at + ttl),
                }
            }
            PlanType::Free => QuotaSnapshot {
                executions_used: monthly_used,
                executions_limit: (self.config.quota_free_max_monthly_executions > 0)
                    .then_some(self.config.quota_free_max_monthly_executions),
                max_providers: (self.config.quota_free_max_providers > 0)
                    .then_some(self.config.quota_free_max_providers),
                max_tools: (self.config.quota_free_max_tools > 0)
                    .then_some(self.config.quota_free_max_tools),
                exports_disabled: false,
                sandbox_expires_at: None,
            },
            PlanType::Pro | PlanType::Enterprise => QuotaSnapshot {
                executions_used: monthly_used,
                executions_limit: None,
                max_providers: None,
                max_tools: None,
                exports_disabled: false,
                sandbox_expires_at: None,
            },
        }
    }
}
