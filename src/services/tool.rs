use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use crate::db::models::{ApiProvider, ApiTool, HttpMethod, ParameterType, ToolParameter};
use crate::error::AppError;
use crate::services::quota::QuotaService;
use crate::services::tool_cache::ToolCacheManager;
use crate::util::sanitizer::clean_description;
use crate::util::ssrf::SsrfValidator;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolParameterRequest {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub param_type: Option<ParameterType>,
    pub description: Option<String>,
    pub required: Option<bool>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateApiToolRequest {
    pub name: Option<String>,
    pub code: Option<String>,
    pub enabled: Option<bool>,
    pub description: Option<String>,
    pub provider_id: Option<i64>,
    pub endpoint_path: Option<String>,
    pub http_method: Option<HttpMethod>,
    pub body_payload_template: Option<String>,
    pub parameters: Option<Vec<ToolParameterRequest>>,
    pub is_exportable: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateApiToolRequest {
    pub name: Option<String>,
    pub code: Option<String>,
    pub description: Option<String>,
    pub provider_id: Option<i64>,
    pub endpoint_path: Option<String>,
    pub http_method: Option<HttpMethod>,
    pub body_payload_template: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    pub parameters: Option<Vec<ToolParameterRequest>>,
    pub is_exportable: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolParameterResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub param_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiToolResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_method: Option<String>,
    pub enabled: bool,
    pub healthy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_health_check: Option<DateTime<Utc>>,
    pub is_exportable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_payload_template: Option<String>,
    pub parameters: Vec<ToolParameterResponse>,
}

#[derive(Clone)]
pub struct ApiToolService {
    db: PgPool,
    quota: QuotaService,
    tool_cache: ToolCacheManager,
    http_client: reqwest::Client,
    ssrf: Arc<SsrfValidator>,
}

impl ApiToolService {
    pub fn new(
        db: PgPool,
        quota: QuotaService,
        tool_cache: ToolCacheManager,
        http_client: reqwest::Client,
        ssrf: Arc<SsrfValidator>,
    ) -> Self {
        Self {
            db,
            quota,
            tool_cache,
            http_client,
            ssrf,
        }
    }

    pub async fn create_tool(
        &self,
        tenant_id: &str,
        req: CreateApiToolRequest,
    ) -> Result<(), AppError> {
        self.quota.check_tool_quota(tenant_id, 1).await?;
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;
        insert_tool_in_tx(&mut tx, tenant_id, req).await?;
        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(())
    }

    pub async fn create_tools_batch(
        &self,
        tenant_id: &str,
        requests: Vec<CreateApiToolRequest>,
    ) -> Result<usize, AppError> {
        if !requests.is_empty() {
            self.quota
                .check_tool_quota(tenant_id, requests.len() as i64)
                .await?;
        }
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;
        let count = requests.len();
        for req in requests {
            insert_tool_in_tx(&mut tx, tenant_id, req).await?;
        }
        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(count)
    }

    pub async fn list_tools(&self, tenant_id: &str) -> Result<Vec<ApiToolResponse>, AppError> {
        let tools = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE tenant_id = $1 ORDER BY id ASC",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let providers =
            sqlx::query_as::<_, ApiProvider>("SELECT * FROM api_providers WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_all(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;
        let provider_names: HashMap<i64, Option<String>> =
            providers.into_iter().map(|p| (p.id, p.name)).collect();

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

        let mut out = Vec::with_capacity(tools.len());
        for t in tools {
            let pname = provider_names.get(&t.provider_id).cloned().flatten();
            let tparams = params_by_tool.remove(&t.id).unwrap_or_default();
            out.push(to_response(t, pname, tparams));
        }
        Ok(out)
    }

    pub async fn get_tool(&self, tenant_id: &str, id: i64) -> Result<ApiToolResponse, AppError> {
        let tool = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("ApiTool not found with id: {id}")))?;

        let provider_name: Option<String> =
            sqlx::query_scalar("SELECT name FROM api_providers WHERE id = $1 AND tenant_id = $2")
                .bind(tool.provider_id)
                .bind(tenant_id)
                .fetch_optional(&self.db)
                .await
                .map_err(AppError::from_sqlx)?
                .flatten();

        let params = sqlx::query_as::<_, ToolParameter>(
            "SELECT * FROM tool_parameters WHERE api_tool_id = $1 AND tenant_id = $2 ORDER BY id ASC",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(to_response(tool, provider_name, params))
    }

    pub async fn update_tool(
        &self,
        tenant_id: &str,
        id: i64,
        req: UpdateApiToolRequest,
    ) -> Result<ApiToolResponse, AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let mut cur = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("ApiTool not found with id: {id}")))?;

        if let Some(pid) = req.provider_id {
            let exists: Option<i64> =
                sqlx::query_scalar("SELECT id FROM api_providers WHERE id = $1 AND tenant_id = $2")
                    .bind(pid)
                    .bind(tenant_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(AppError::from_sqlx)?;
            if exists.is_none() {
                return Err(AppError::NotFound(format!(
                    "Provider not found with id: {pid}"
                )));
            }
            cur.provider_id = pid;
        }

        if let Some(name) = req.name {
            cur.name = Some(name);
        }
        if let Some(code) = req.code {
            cur.code = Some(code);
        }
        if let Some(ref desc) = req.description {
            cur.description = Some(clean_description(Some(desc)));
        }
        if let Some(path) = req.endpoint_path {
            cur.endpoint_path = Some(path);
        }
        if let Some(tpl) = req.body_payload_template {
            cur.body_payload_template = Some(tpl);
        }
        if let Some(method) = req.http_method {
            cur.http_method = Some(method.as_str().to_string());
        }
        if let Some(exp) = req.is_exportable {
            cur.is_exportable = exp;
        }
        cur.enabled = req.enabled;
        cur.healthy = req.enabled;

        let updated = sqlx::query_as::<_, ApiTool>(
            r#"
            UPDATE api_tools
            SET name = $1, code = $2, description = $3, provider_id = $4,
                endpoint_path = $5, http_method = $6, body_payload_template = $7,
                enabled = $8, healthy = $9, is_exportable = $10, updated_at = NOW()
            WHERE id = $11 AND tenant_id = $12
            RETURNING *
            "#,
        )
        .bind(&cur.name)
        .bind(&cur.code)
        .bind(&cur.description)
        .bind(cur.provider_id)
        .bind(&cur.endpoint_path)
        .bind(&cur.http_method)
        .bind(&cur.body_payload_template)
        .bind(cur.enabled)
        .bind(cur.healthy)
        .bind(cur.is_exportable)
        .bind(id)
        .bind(tenant_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        if let Some(new_params) = req.parameters {
            sqlx::query("DELETE FROM tool_parameters WHERE api_tool_id = $1 AND tenant_id = $2")
                .bind(id)
                .bind(tenant_id)
                .execute(&mut *tx)
                .await
                .map_err(AppError::from_sqlx)?;

            for p in new_params {
                insert_param_in_tx(&mut tx, tenant_id, id, p).await?;
            }
        }

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        self.get_tool(tenant_id, updated.id).await
    }

    pub async fn delete_tool(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM api_tools WHERE id = $1 AND tenant_id = $2")
                .bind(id)
                .bind(tenant_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(AppError::from_sqlx)?;
        if exists.is_none() {
            return Err(AppError::NotFound(format!(
                "ApiTool not found with id: {id}"
            )));
        }

        sqlx::query(
            "UPDATE tool_execution_logs SET api_tool_id = NULL WHERE api_tool_id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        sqlx::query("DELETE FROM tool_parameters WHERE api_tool_id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::from_sqlx)?;

        sqlx::query("DELETE FROM api_tools WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::from_sqlx)?;

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(())
    }

    pub async fn update_tool_status(
        &self,
        tenant_id: &str,
        id: i64,
        enabled: bool,
    ) -> Result<ApiToolResponse, AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let tool = sqlx::query_as::<_, ApiTool>(
            "UPDATE api_tools SET enabled = $1, healthy = $1, updated_at = NOW() WHERE id = $2 AND tenant_id = $3 RETURNING *",
        )
        .bind(enabled)
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("ApiTool not found with id: {id}")))?;

        if enabled {
            sqlx::query(
                "UPDATE api_providers SET enabled = TRUE, updated_at = NOW() WHERE id = $1 AND tenant_id = $2 AND enabled = FALSE",
            )
            .bind(tool.provider_id)
            .bind(tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::from_sqlx)?;
        }

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        self.get_tool(tenant_id, id).await
    }

    pub async fn validate_tool_health(
        &self,
        tenant_id: &str,
        id: i64,
    ) -> Result<ApiToolResponse, AppError> {
        let tool = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("ApiTool not found with id: {id}")))?;

        let provider = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE id = $1 AND tenant_id = $2",
        )
        .bind(tool.provider_id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let is_healthy = match provider {
            Some(p) => match self.ssrf.validate_url(&p.base_url).await {
                Ok(_) => match self.http_client.head(&p.base_url).send().await {
                    Ok(resp) => resp.status().is_success() || resp.status().is_redirection(),
                    Err(_) => false,
                },
                Err(_) => false,
            },
            None => false,
        };

        sqlx::query(
            "UPDATE api_tools SET healthy = $1, last_health_check = NOW(), updated_at = NOW() WHERE id = $2 AND tenant_id = $3",
        )
        .bind(is_healthy)
        .bind(id)
        .bind(tenant_id)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        self.get_tool(tenant_id, id).await
    }
}

async fn insert_tool_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    req: CreateApiToolRequest,
) -> Result<i64, AppError> {
    let tool_code = req
        .code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let exists: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM api_tools WHERE code = $1 AND tenant_id = $2")
            .bind(&tool_code)
            .bind(tenant_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?;

    if exists > 0 {
        return Err(AppError::BadRequest(format!(
            "Tool with code {tool_code} already exists"
        )));
    }

    let provider_id = req
        .provider_id
        .ok_or_else(|| AppError::BadRequest("providerId is required".to_string()))?;

    let provider_exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM api_providers WHERE id = $1 AND tenant_id = $2")
            .bind(provider_id)
            .bind(tenant_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?;

    if provider_exists.is_none() {
        return Err(AppError::NotFound(format!(
            "Provider not found with id: {provider_id}"
        )));
    }

    let enabled = req.enabled.unwrap_or(true);
    let healthy = enabled;
    let is_exportable = req.is_exportable.unwrap_or(false);
    let cleaned_desc = clean_description(req.description.as_deref());

    let tool_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO api_tools (
            tenant_id, code, enabled, created_at, updated_at,
            name, description, provider_id, endpoint_path, http_method,
            healthy, body_payload_template, is_exportable
        )
        VALUES ($1, $2, $3, NOW(), NOW(), $4, $5, $6, $7, $8, $9, $10, $11)
        RETURNING id
        "#,
    )
    .bind(tenant_id)
    .bind(&tool_code)
    .bind(enabled)
    .bind(&req.name)
    .bind(&cleaned_desc)
    .bind(provider_id)
    .bind(&req.endpoint_path)
    .bind(req.http_method.map(|m| m.as_str().to_string()))
    .bind(healthy)
    .bind(&req.body_payload_template)
    .bind(is_exportable)
    .fetch_one(&mut **tx)
    .await
    .map_err(AppError::from_sqlx)?;

    if let Some(params) = req.parameters {
        for p in params {
            insert_param_in_tx(tx, tenant_id, tool_id, p).await?;
        }
    }

    Ok(tool_id)
}

async fn insert_param_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    tool_id: i64,
    req: ToolParameterRequest,
) -> Result<(), AppError> {
    let code = Uuid::new_v4().to_string();
    let cleaned_desc = clean_description(req.description.as_deref());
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
    .bind(&code)
    .bind(&req.name)
    .bind(req.param_type.map(|t| t.as_str().to_string()))
    .bind(&cleaned_desc)
    .bind(req.required)
    .bind(&req.default_value)
    .bind(tool_id)
    .execute(&mut **tx)
    .await
    .map_err(AppError::from_sqlx)?;
    Ok(())
}

fn to_response(
    t: ApiTool,
    provider_name: Option<String>,
    params: Vec<ToolParameter>,
) -> ApiToolResponse {
    let parameters = params
        .into_iter()
        .map(|p| ToolParameterResponse {
            id: Some(p.id),
            code: p.code,
            name: p.name,
            param_type: p.param_type,
            description: p.description,
            required: p.required,
            default_value: p.default_value,
        })
        .collect();

    ApiToolResponse {
        id: Some(t.id),
        code: t.code,
        name: t.name,
        description: t.description,
        provider_id: Some(t.provider_id),
        provider_name,
        endpoint_path: t.endpoint_path,
        http_method: t.http_method,
        enabled: t.enabled,
        healthy: t.healthy,
        last_health_check: t.last_health_check,
        is_exportable: t.is_exportable,
        body_payload_template: t.body_payload_template,
        parameters,
    }
}
