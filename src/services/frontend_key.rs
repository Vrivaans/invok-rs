use chrono::Utc;
use sqlx::PgPool;

use crate::crypto::{random_base64_url, sha256_base64};
use crate::db::models::FrontendApiKey;
use crate::error::AppError;

pub const FRONTEND_KEY_PREFIX: &str = "ivk_";

#[derive(Clone)]
pub struct FrontendApiKeyService {
    db: PgPool,
}

impl FrontendApiKeyService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    pub async fn generate_key(&self, tenant_id: &str, name: &str) -> Result<String, AppError> {
        let random_seg = random_base64_url(32);
        let raw_key = format!("{FRONTEND_KEY_PREFIX}{tenant_id}_{random_seg}");
        let encrypted_key = sha256_base64(&raw_key);

        let clean_name: String = name.trim().chars().take(100).collect();
        let final_name = if clean_name.is_empty() {
            "New API Key".to_string()
        } else {
            clean_name
        };

        sqlx::query(
            r#"
            INSERT INTO frontend_api_keys (tenant_id, name, encrypted_key, created_at)
            VALUES ($1, $2, $3, NOW())
            "#,
        )
        .bind(tenant_id)
        .bind(&final_name)
        .bind(&encrypted_key)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(raw_key)
    }

    /// Rotates a single per-tenant `"Session UI Key"` on login so the frontend gets an up-to-date
    /// HttpOnly `INVOK_API_KEY` cookie without creating unbounded rows.
    pub async fn rotate_session_ui_key(&self, tenant_id: &str) -> Result<String, AppError> {
        let random_seg = random_base64_url(32);
        let raw_key = format!("{FRONTEND_KEY_PREFIX}{tenant_id}_{random_seg}");
        let encrypted_key = sha256_base64(&raw_key);

        let updated = sqlx::query(
            r#"
            UPDATE frontend_api_keys
            SET encrypted_key = $1, last_used_at = NOW()
            WHERE id = (
                SELECT id FROM frontend_api_keys
                WHERE tenant_id = $2 AND name = 'Session UI Key'
                ORDER BY id ASC LIMIT 1
            ) AND tenant_id = $2
            "#,
        )
        .bind(&encrypted_key)
        .bind(tenant_id)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        if updated.rows_affected() == 0 {
            sqlx::query(
                r#"
                INSERT INTO frontend_api_keys (tenant_id, name, encrypted_key, created_at)
                VALUES ($1, 'Session UI Key', $2, NOW())
                "#,
            )
            .bind(tenant_id)
            .bind(&encrypted_key)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        }

        Ok(raw_key)
    }

    pub async fn list_keys(&self, tenant_id: &str) -> Result<Vec<FrontendApiKey>, AppError> {
        sqlx::query_as::<_, FrontendApiKey>(
            "SELECT * FROM frontend_api_keys WHERE tenant_id = $1 ORDER BY created_at DESC",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)
    }

    pub async fn delete_key(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        sqlx::query("DELETE FROM frontend_api_keys WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        Ok(())
    }

    pub async fn validate_key_and_get_tenant(&self, raw_key: &str) -> Option<String> {
        if !raw_key.starts_with(FRONTEND_KEY_PREFIX) {
            return None;
        }
        let mut parts = raw_key.splitn(3, '_');
        let _prefix = parts.next()?;
        let tenant_id = parts.next()?;
        let _random = parts.next()?;
        if tenant_id.trim().is_empty() {
            return None;
        }

        let target_hash = sha256_base64(raw_key);
        let keys = sqlx::query_as::<_, FrontendApiKey>(
            "SELECT * FROM frontend_api_keys WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .ok()?;

        for key in keys {
            if key.encrypted_key == target_hash {
                let _ = sqlx::query(
                    "UPDATE frontend_api_keys SET last_used_at = $1 WHERE id = $2 AND tenant_id = $3",
                )
                .bind(Utc::now())
                .bind(key.id)
                .bind(tenant_id)
                .execute(&self.db)
                .await;
                return Some(tenant_id.to_string());
            }
        }
        None
    }
}
