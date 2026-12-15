use dashmap::DashMap;
use sqlx::PgPool;
use std::collections::HashMap;
use std::sync::Arc;

use crate::db::models::{ApiProvider, ApiTool, ToolParameter};
use crate::db::DEFAULT_TENANT_ID;
use crate::error::AppError;

#[derive(Debug, Clone)]
pub struct CachedTool {
    pub tool: ApiTool,
    pub provider: ApiProvider,
    pub parameters: Vec<ToolParameter>,
}

#[derive(Clone)]
pub struct ToolCacheManager {
    db: PgPool,
    cache: Arc<DashMap<String, HashMap<String, CachedTool>>>,
}

impl ToolCacheManager {
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            cache: Arc::new(DashMap::new()),
        }
    }

    pub fn normalize_tenant(tenant_id: Option<&str>) -> String {
        tenant_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_TENANT_ID)
            .to_string()
    }

    pub async fn preload_default(&self) {
        if let Err(e) = self.refresh_cache(DEFAULT_TENANT_ID).await {
            tracing::warn!(error = %e, "Failed preloading DEFAULT tenant tool cache");
        }
    }

    pub async fn refresh_cache(&self, tenant_id: &str) -> Result<usize, AppError> {
        let tenant = Self::normalize_tenant(Some(tenant_id));
        let loaded = self.load_tenant_tools(&tenant).await?;
        let count = loaded.len();
        self.cache.insert(tenant, loaded);
        Ok(count)
    }

    pub async fn get_all_cached_tools(&self, tenant_id: &str) -> Result<Vec<CachedTool>, AppError> {
        let tenant = Self::normalize_tenant(Some(tenant_id));
        if !self.cache.contains_key(&tenant) {
            self.refresh_cache(&tenant).await?;
        }
        let tools = self
            .cache
            .get(&tenant)
            .map(|entry| {
                entry
                    .values()
                    .filter(|ct| ct.tool.enabled)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Ok(tools)
    }

    pub async fn get_cached_tool(
        &self,
        tenant_id: &str,
        tool_code: &str,
    ) -> Result<Option<CachedTool>, AppError> {
        let tenant = Self::normalize_tenant(Some(tenant_id));
        if !self.cache.contains_key(&tenant) {
            self.refresh_cache(&tenant).await?;
        }
        Ok(self
            .cache
            .get(&tenant)
            .and_then(|entry| entry.get(tool_code).filter(|ct| ct.tool.enabled).cloned()))
    }

    pub fn evict_tenant(&self, tenant_id: &str) {
        let tenant = Self::normalize_tenant(Some(tenant_id));
        self.cache.remove(&tenant);
    }

    pub fn tenant_count(&self) -> usize {
        self.cache.len()
    }

    pub fn total_tool_count(&self) -> usize {
        self.cache.iter().map(|entry| entry.value().len()).sum()
    }

    #[cfg(test)]
    pub fn insert_for_test(&self, tenant_id: &str, cached: CachedTool) {
        let tenant = Self::normalize_tenant(Some(tenant_id));
        let code = cached.tool.code.clone().unwrap_or_default();
        self.cache.entry(tenant).or_default().insert(code, cached);
    }

    async fn load_tenant_tools(
        &self,
        tenant_id: &str,
    ) -> Result<HashMap<String, CachedTool>, AppError> {
        let tools = sqlx::query_as::<_, ApiTool>(
            r#"
            SELECT t.*
            FROM api_tools t
            JOIN api_providers p ON p.id = t.provider_id AND p.tenant_id = t.tenant_id
            WHERE t.tenant_id = $1 AND t.enabled = TRUE AND p.enabled = TRUE
            ORDER BY t.id ASC
            "#,
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        if tools.is_empty() {
            return Ok(HashMap::new());
        }

        let providers = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE tenant_id = $1 AND enabled = TRUE",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let provider_map: HashMap<i64, ApiProvider> =
            providers.into_iter().map(|p| (p.id, p)).collect();

        let params = sqlx::query_as::<_, ToolParameter>(
            "SELECT * FROM tool_parameters WHERE tenant_id = $1 ORDER BY id ASC",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let mut params_by_tool: HashMap<i64, Vec<ToolParameter>> = HashMap::new();
        for p in params {
            if let Some(tid) = p.api_tool_id {
                params_by_tool.entry(tid).or_default().push(p);
            }
        }

        let mut map = HashMap::with_capacity(tools.len());
        for tool in tools {
            let Some(code) = tool.code.clone().filter(|c| !c.trim().is_empty()) else {
                continue;
            };
            let Some(provider) = provider_map.get(&tool.provider_id).cloned() else {
                continue;
            };
            let tool_params = params_by_tool.remove(&tool.id).unwrap_or_default();
            map.insert(
                code,
                CachedTool {
                    tool,
                    provider,
                    parameters: tool_params,
                },
            );
        }

        Ok(map)
    }
}
