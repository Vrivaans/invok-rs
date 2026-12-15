use chrono::{Duration, Utc};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

use crate::config::AppConfig;
use crate::error::AppError;
use crate::services::dynamic_token::DynamicTokenManager;
use crate::services::tool_cache::ToolCacheManager;

#[derive(Clone)]
pub struct SandboxService {
    db: PgPool,
    config: Arc<AppConfig>,
    tool_cache: ToolCacheManager,
    dynamic_tokens: DynamicTokenManager,
}

impl SandboxService {
    pub fn new(
        db: PgPool,
        config: Arc<AppConfig>,
        tool_cache: ToolCacheManager,
        dynamic_tokens: DynamicTokenManager,
    ) -> Self {
        Self {
            db,
            config,
            tool_cache,
            dynamic_tokens,
        }
    }

    pub async fn seed_sandbox(&self, tenant_id: &str) -> Result<(), AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let provider_id: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO api_providers (
                tenant_id, code, enabled, created_at, updated_at,
                name, base_url, authentication_type, api_key_location,
                custom_headers_json, is_exportable
            )
            VALUES (
                $1, 'open-meteo-forecast', TRUE, NOW(), NOW(),
                'Open-Meteo Forecast', 'https://api.open-meteo.com', 'NONE', 'NONE',
                '{"Accept":"application/json","User-Agent":"Invok/1.0"}', TRUE
            )
            RETURNING id
            "#,
        )
        .bind(tenant_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        let tool_id: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO api_tools (
                tenant_id, code, enabled, created_at, updated_at,
                name, description, provider_id, endpoint_path, http_method,
                healthy, is_exportable
            )
            VALUES (
                $1, 'open-meteo-get-forecast', TRUE, NOW(), NOW(),
                'Get Weather Forecast',
                'Gets current conditions and hourly weather forecast by coordinates (latitude/longitude) via Open-Meteo.',
                $2, '/v1/forecast', 'GET', TRUE, TRUE
            )
            RETURNING id
            "#,
        )
        .bind(tenant_id)
        .bind(provider_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        let params = [
            (
                "latitude",
                "NUMBER",
                true,
                "-34.60",
                "Latitude in WGS84 coordinates (e.g. -34.60 for Buenos Aires, 52.52 for Berlin).",
            ),
            (
                "longitude",
                "NUMBER",
                true,
                "-58.38",
                "Longitude in WGS84 coordinates (e.g. -58.38 for Buenos Aires, 13.41 for Berlin).",
            ),
            (
                "current",
                "STRING",
                false,
                "temperature_2m,relative_humidity_2m,wind_speed_10m",
                "Comma-separated current weather variables (e.g. temperature_2m,relative_humidity_2m,wind_speed_10m).",
            ),
            (
                "hourly",
                "STRING",
                false,
                "temperature_2m,relative_humidity_2m,precipitation",
                "Comma-separated hourly forecast variables (great to see TOON tabular compression on arrays).",
            ),
            (
                "timezone",
                "STRING",
                false,
                "auto",
                "Timezone for timestamps (e.g. auto, UTC, America/New_York).",
            ),
            (
                "forecast_days",
                "NUMBER",
                false,
                "3",
                "Number of forecast days to return (1-16).",
            ),
        ];

        for (name, ptype, required, default_val, desc) in params {
            let param_code = Uuid::new_v4().to_string();
            sqlx::query(
                r#"
                INSERT INTO tool_parameters (
                    tenant_id, code, enabled, created_at, updated_at,
                    name, type, description, required, default_value, api_tool_id
                )
                VALUES ($1, $2, TRUE, NOW(), NOW(), $3, $4, $5, $6, $7, $8)
                "#,
            )
            .bind(tenant_id)
            .bind(&param_code)
            .bind(name)
            .bind(ptype)
            .bind(desc)
            .bind(required)
            .bind(default_val)
            .bind(tool_id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::from_sqlx)?;
        }

        tx.commit().await.map_err(AppError::from_sqlx)?;
        let _ = self.tool_cache.refresh_cache(tenant_id).await;
        Ok(())
    }

    pub async fn cleanup_expired_sandboxes(&self) -> usize {
        let cutoff = Utc::now() - Duration::hours(self.config.sandbox_ttl_hours.max(1));
        let tenants: Vec<String> = match sqlx::query_scalar(
            "SELECT tenant_id FROM admin_credentials WHERE plan_type = 'TEST' AND created_at < $1",
        )
        .bind(cutoff)
        .fetch_all(&self.db)
        .await
        {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!(error = %e, "Failed querying expired sandboxes");
                return 0;
            }
        };

        let mut cleaned = 0usize;
        for tenant_id in tenants {
            if let Err(e) = self.delete_tenant_data(&tenant_id).await {
                tracing::warn!(tenant_id = %tenant_id, error = %e, "Failed deleting expired sandbox");
            } else {
                cleaned += 1;
            }
        }
        if cleaned > 0 {
            tracing::info!(
                cleaned_count = cleaned,
                "Cleaned up expired sandbox tenants"
            );
        }
        cleaned
    }

    async fn delete_tenant_data(&self, tenant_id: &str) -> Result<(), AppError> {
        let provider_ids: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM api_providers WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_all(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;

        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        sqlx::query(
            "DELETE FROM tool_execution_logs WHERE tenant_id = $1 OR api_tool_id IN (SELECT id FROM api_tools WHERE tenant_id = $1)",
        )
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        sqlx::query(
            "DELETE FROM tool_parameters WHERE tenant_id = $1 OR api_tool_id IN (SELECT id FROM api_tools WHERE tenant_id = $1)",
        )
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        for table in [
            "api_tools",
            "api_providers",
            "access_tokens",
            "frontend_api_keys",
            "intent_memories",
            "knowledge_memories",
            "admin_credentials",
        ] {
            let query = format!("DELETE FROM {table} WHERE tenant_id = $1");
            sqlx::query(&query)
                .bind(tenant_id)
                .execute(&mut *tx)
                .await
                .map_err(AppError::from_sqlx)?;
        }

        tx.commit().await.map_err(AppError::from_sqlx)?;

        self.tool_cache.evict_tenant(tenant_id);
        self.dynamic_tokens.invalidate_tokens(&provider_ids);
        Ok(())
    }
}
