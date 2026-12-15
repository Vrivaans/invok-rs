use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::PgPool;
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

use crate::crypto::EncryptionService;
use crate::db::models::{ApiProvider, ApiTool, ToolParameter};
use crate::error::AppError;
use crate::services::quota::QuotaService;

const MASKED_API_KEY: &str = "<YOUR_API_KEY>";
const MASKED_SECONDARY_KEY: &str = "<YOUR_SECONDARY_KEY>";
const MASKED_DYNAMIC_AUTH: &str = "<YOUR_DYNAMIC_AUTH>";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportToolParameterDto {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub param_type: Option<String>,
    pub description: Option<String>,
    pub required: Option<bool>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportApiToolDto {
    pub name: Option<String>,
    pub code: Option<String>,
    pub description: Option<String>,
    pub endpoint_path: Option<String>,
    pub body_payload_template: Option<String>,
    pub http_method: Option<String>,
    pub parameters: Vec<ExportToolParameterDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportApiProviderDto {
    pub id: i64,
    pub name: Option<String>,
    pub code: Option<String>,
    pub base_url: String,
    pub authentication_type: Option<String>,
    pub api_key_location: Option<String>,
    pub api_key_name: Option<String>,
    pub api_key_value: Option<String>,
    pub secondary_api_key_name: Option<String>,
    pub secondary_api_key_value: Option<String>,
    pub secondary_api_key_location: Option<String>,
    pub is_dynamic_auth: bool,
    pub dynamic_auth_url: Option<String>,
    pub dynamic_auth_method: Option<String>,
    pub dynamic_auth_payload_type: Option<String>,
    pub dynamic_auth_payload_location: Option<String>,
    pub dynamic_auth_payload: Option<String>,
    pub dynamic_auth_token_extraction_path: Option<String>,
    pub dynamic_auth_invalidation_keywords: Option<String>,
    pub custom_headers: Option<BTreeMap<String, String>>,
    pub tools: Vec<ExportApiToolDto>,
}

#[derive(Clone)]
pub struct ExportService {
    db: PgPool,
    encryption: EncryptionService,
    quota: QuotaService,
}

impl ExportService {
    pub fn new(db: PgPool, encryption: EncryptionService, quota: QuotaService) -> Self {
        Self {
            db,
            encryption,
            quota,
        }
    }

    pub async fn export_providers(
        &self,
        tenant_id: &str,
        provider_ids: Option<&[i64]>,
    ) -> Result<Vec<ExportApiProviderDto>, AppError> {
        self.quota.check_export_allowed(tenant_id).await?;

        let providers = match provider_ids {
            Some(ids) if !ids.is_empty() => sqlx::query_as::<_, ApiProvider>(
                "SELECT * FROM api_providers WHERE tenant_id = $1 AND is_exportable = TRUE AND enabled = TRUE AND id = ANY($2) ORDER BY id ASC",
            )
            .bind(tenant_id)
            .bind(ids)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?,
            _ => sqlx::query_as::<_, ApiProvider>(
                "SELECT * FROM api_providers WHERE tenant_id = $1 AND is_exportable = TRUE AND enabled = TRUE ORDER BY id ASC",
            )
            .bind(tenant_id)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?,
        };

        if providers.is_empty() {
            return Ok(Vec::new());
        }

        let pids: Vec<i64> = providers.iter().map(|p| p.id).collect();
        let tools = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE tenant_id = $1 AND provider_id = ANY($2) AND is_exportable = TRUE AND enabled = TRUE ORDER BY id ASC",
        )
        .bind(tenant_id)
        .bind(&pids)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let tids: Vec<i64> = tools.iter().map(|t| t.id).collect();
        let params = if tids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, ToolParameter>(
                "SELECT * FROM tool_parameters WHERE tenant_id = $1 AND api_tool_id = ANY($2) ORDER BY id ASC",
            )
            .bind(tenant_id)
            .bind(&tids)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
        };

        let mut params_by_tool: HashMap<i64, Vec<ToolParameter>> = HashMap::new();
        for p in params {
            if let Some(tid) = p.api_tool_id {
                params_by_tool.entry(tid).or_default().push(p);
            }
        }

        let mut tools_by_provider: HashMap<i64, Vec<ApiTool>> = HashMap::new();
        for t in tools {
            tools_by_provider.entry(t.provider_id).or_default().push(t);
        }

        let mut out = Vec::new();
        for p in providers {
            let ptools = tools_by_provider.remove(&p.id).unwrap_or_default();
            if ptools.is_empty() {
                continue;
            }

            let mut seen_codes = HashSet::new();
            let mut export_tools = Vec::new();
            for t in ptools {
                let dedup_key = t
                    .code
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("generated-key-{}", Uuid::new_v4()));

                if !seen_codes.insert(dedup_key) {
                    continue;
                }

                let tparams = params_by_tool.remove(&t.id).unwrap_or_default();
                let export_params = tparams
                    .into_iter()
                    .map(|tp| ExportToolParameterDto {
                        name: tp.name,
                        param_type: tp.param_type,
                        description: tp.description,
                        required: tp.required,
                        default_value: tp.default_value,
                    })
                    .collect();

                export_tools.push(ExportApiToolDto {
                    name: t.name,
                    code: t.code,
                    description: t.description,
                    endpoint_path: t.endpoint_path,
                    body_payload_template: t.body_payload_template,
                    http_method: t.http_method,
                    parameters: export_params,
                });
            }

            if export_tools.is_empty() {
                continue;
            }

            let masked_api_key = p.api_key_value.as_ref().map(|_| MASKED_API_KEY.to_string());
            let masked_secondary = p
                .secondary_api_key_value
                .as_ref()
                .map(|_| MASKED_SECONDARY_KEY.to_string());
            let masked_dyn_payload = mask_dynamic_payload(p.dynamic_auth_payload.as_deref());
            let custom_headers =
                parse_custom_headers(&self.encryption, p.custom_headers_json.as_deref());

            out.push(ExportApiProviderDto {
                id: p.id,
                name: p.name,
                code: p.code,
                base_url: p.base_url,
                authentication_type: p.authentication_type,
                api_key_location: p.api_key_location,
                api_key_name: p.api_key_name,
                api_key_value: masked_api_key,
                secondary_api_key_name: p.secondary_api_key_name,
                secondary_api_key_value: masked_secondary,
                secondary_api_key_location: p.secondary_api_key_location,
                is_dynamic_auth: p.is_dynamic_auth,
                dynamic_auth_url: p.dynamic_auth_url,
                dynamic_auth_method: p.dynamic_auth_method,
                dynamic_auth_payload_type: p.dynamic_auth_payload_type,
                dynamic_auth_payload_location: p.dynamic_auth_payload_location,
                dynamic_auth_payload: masked_dyn_payload,
                dynamic_auth_token_extraction_path: p.dynamic_auth_token_extraction_path,
                dynamic_auth_invalidation_keywords: p.dynamic_auth_invalidation_keywords,
                custom_headers,
                tools: export_tools,
            });
        }

        Ok(out)
    }
}

fn mask_dynamic_payload(raw: Option<&str>) -> Option<String> {
    let text = raw?;
    if text.trim().is_empty() {
        return Some(text.to_string());
    }
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return Some(text.to_string());
    };
    let mut masked = Map::with_capacity(map.len());
    for (k, v) in map {
        if v.is_null() {
            masked.insert(k, Value::Null);
        } else {
            masked.insert(k, Value::String(MASKED_DYNAMIC_AUTH.to_string()));
        }
    }
    serde_json::to_string(&masked)
        .ok()
        .or_else(|| Some(text.to_string()))
}

fn parse_custom_headers(
    encryption: &EncryptionService,
    raw: Option<&str>,
) -> Option<BTreeMap<String, String>> {
    let text = raw.map(str::trim).filter(|s| !s.is_empty())?;
    let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(text) else {
        return None;
    };
    if map.is_empty() {
        return None;
    }
    let dec_map: BTreeMap<String, String> = map
        .into_iter()
        .map(|(k, v)| {
            let val = if v.trim().is_empty() {
                v
            } else {
                encryption.decrypt(&v).unwrap_or(v)
            };
            (k, val)
        })
        .collect();
    Some(dec_map)
}
