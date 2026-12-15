use serde_json::{Map, Value};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

use crate::crypto::EncryptionService;
use crate::db::models::{
    ApiKeyLocation, ApiProvider, AuthenticationType, DynamicAuthMethod, DynamicAuthPayloadLocation,
    DynamicAuthPayloadType, HttpMethod, ParameterType,
};
use crate::error::AppError;
use crate::services::openapi_parser::{
    parse_openapi_spec, ImportApiProviderRequest, ImportApiToolRequest,
};
use crate::services::quota::QuotaService;
use crate::services::tool_cache::ToolCacheManager;
use crate::util::sanitizer::clean_description;

const MASKED_API_KEY: &str = "<YOUR_API_KEY>";
const MASKED_SECONDARY_KEY: &str = "<YOUR_SECONDARY_KEY>";
const MASKED_DYNAMIC_AUTH: &str = "<YOUR_DYNAMIC_AUTH>";
const DEFAULT_INVALIDATION_KEYWORDS: &str =
    "invalid_token,token_expired,unauthorized,expired_token";

#[derive(Clone)]
pub struct ImportService {
    db: PgPool,
    encryption: EncryptionService,
    quota: QuotaService,
    tool_cache: ToolCacheManager,
}

impl ImportService {
    pub fn new(
        db: PgPool,
        encryption: EncryptionService,
        quota: QuotaService,
        tool_cache: ToolCacheManager,
    ) -> Self {
        Self {
            db,
            encryption,
            quota,
            tool_cache,
        }
    }

    pub async fn import_raw(&self, tenant_id: &str, raw_payload: &str) -> Result<(), AppError> {
        let trimmed = raw_payload.trim();
        if trimmed.is_empty() {
            return Err(AppError::BadRequest(
                "El payload de importación está vacío.".to_string(),
            ));
        }

        let requests: Vec<ImportApiProviderRequest> = if trimmed.starts_with('[') {
            serde_json::from_str(trimmed)
                .map_err(|e| AppError::Internal(format!("Error parsing Invok JSON: {e}")))?
        } else {
            parse_openapi_spec(trimmed)
                .map_err(|e| AppError::Internal(format!("Error parseando OpenAPI/Swagger: {e}")))?
        };

        self.import_providers(tenant_id, requests).await
    }

    pub async fn import_providers(
        &self,
        tenant_id: &str,
        requests: Vec<ImportApiProviderRequest>,
    ) -> Result<(), AppError> {
        if requests.is_empty() {
            return Ok(());
        }

        self.enforce_import_quotas(tenant_id, &requests).await?;

        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        for req in requests {
            let provider_id = self.upsert_provider(&mut tx, tenant_id, &req).await?;

            // Deduplicate tools by code (first wins), giving blank codes synthetic keys
            let mut deduped_tools: Vec<(String, ImportApiToolRequest)> = Vec::new();
            let mut seen_codes: HashSet<String> = HashSet::new();
            if let Some(tools) = req.tools {
                for t in tools {
                    let explicit_code = t
                        .code
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    if let Some(code) = explicit_code {
                        if seen_codes.insert(code.clone()) {
                            deduped_tools.push((code, t));
                        }
                    } else {
                        deduped_tools.push((Uuid::new_v4().to_string(), t));
                    }
                }
            }

            for (tool_code, tool_req) in deduped_tools {
                self.upsert_tool(&mut tx, tenant_id, provider_id, &tool_code, &tool_req)
                    .await?;
            }
        }

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(())
    }

    async fn enforce_import_quotas(
        &self,
        tenant_id: &str,
        requests: &[ImportApiProviderRequest],
    ) -> Result<(), AppError> {
        let mut new_providers: i64 = 0;
        let mut new_tools: i64 = 0;
        let mut resolved_providers: HashMap<String, Option<i64>> = HashMap::new();

        for req in requests {
            let raw_code = req.code.as_deref().map(str::trim).filter(|s| !s.is_empty());

            let existing_provider_id = if let Some(code) = raw_code {
                if let Some(cached) = resolved_providers.get(code) {
                    *cached
                } else {
                    let found: Option<i64> = sqlx::query_scalar(
                        "SELECT id FROM api_providers WHERE code = $1 AND tenant_id = $2 LIMIT 1",
                    )
                    .bind(code)
                    .bind(tenant_id)
                    .fetch_optional(&self.db)
                    .await
                    .map_err(AppError::from_sqlx)?;

                    if found.is_none() {
                        new_providers += 1;
                    }
                    resolved_providers.insert(code.to_string(), found);
                    found
                }
            } else {
                new_providers += 1;
                None
            };

            let mut seen_tool_codes: HashSet<String> = HashSet::new();
            if let Some(ref tools) = req.tools {
                for t in tools {
                    let tcode = t.code.as_deref().map(str::trim).filter(|s| !s.is_empty());
                    let Some(tc) = tcode else {
                        new_tools += 1;
                        continue;
                    };
                    if !seen_tool_codes.insert(tc.to_string()) {
                        continue;
                    }
                    match existing_provider_id {
                        None => new_tools += 1,
                        Some(pid) => {
                            let exists: Option<i64> = sqlx::query_scalar(
                                "SELECT id FROM api_tools WHERE code = $1 AND provider_id = $2 AND tenant_id = $3 LIMIT 1",
                            )
                            .bind(tc)
                            .bind(pid)
                            .bind(tenant_id)
                            .fetch_optional(&self.db)
                            .await
                            .map_err(AppError::from_sqlx)?;
                            if exists.is_none() {
                                new_tools += 1;
                            }
                        }
                    }
                }
            }
        }

        if new_providers > 0 {
            self.quota
                .check_provider_quota(tenant_id, new_providers)
                .await?;
        }
        if new_tools > 0 {
            self.quota.check_tool_quota(tenant_id, new_tools).await?;
        }
        Ok(())
    }

    async fn upsert_provider(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        tenant_id: &str,
        req: &ImportApiProviderRequest,
    ) -> Result<i64, AppError> {
        let code = req
            .code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let existing = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE code = $1 AND tenant_id = $2 LIMIT 1",
        )
        .bind(&code)
        .bind(tenant_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(AppError::from_sqlx)?;

        let name = req
            .name
            .clone()
            .or_else(|| existing.as_ref().and_then(|p| p.name.clone()));
        let base_url = req
            .base_url
            .clone()
            .or_else(|| existing.as_ref().map(|p| p.base_url.clone()))
            .unwrap_or_default();

        let auth_type = req
            .authentication_type
            .map(|a| a.as_str().to_string())
            .or_else(|| {
                existing
                    .as_ref()
                    .and_then(|p| p.authentication_type.clone())
            })
            .unwrap_or_else(|| AuthenticationType::None.as_str().to_string());

        let key_loc = req
            .api_key_location
            .map(|l| l.as_str().to_string())
            .or_else(|| existing.as_ref().and_then(|p| p.api_key_location.clone()))
            .unwrap_or_else(|| ApiKeyLocation::None.as_str().to_string());

        let key_name = req
            .api_key_name
            .clone()
            .or_else(|| existing.as_ref().and_then(|p| p.api_key_name.clone()));

        let api_key_value = match req.api_key_value.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() && v != MASKED_API_KEY => Some(
                self.encryption
                    .encrypt(v)
                    .map_err(|e| AppError::Internal(e.to_string()))?,
            ),
            _ => existing.as_ref().and_then(|p| p.api_key_value.clone()),
        };

        let sec_name = req.secondary_api_key_name.clone().or_else(|| {
            existing
                .as_ref()
                .and_then(|p| p.secondary_api_key_name.clone())
        });

        let sec_loc = req
            .secondary_api_key_location
            .map(|l| l.as_str().to_string())
            .or_else(|| {
                existing
                    .as_ref()
                    .and_then(|p| p.secondary_api_key_location.clone())
            });

        let sec_value = match req.secondary_api_key_value.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() && v != MASKED_API_KEY && v != MASKED_SECONDARY_KEY => Some(
                self.encryption
                    .encrypt(v)
                    .map_err(|e| AppError::Internal(e.to_string()))?,
            ),
            _ => existing
                .as_ref()
                .and_then(|p| p.secondary_api_key_value.clone()),
        };

        let custom_headers_json = match req.custom_headers {
            Some(ref map) if map.is_empty() => None,
            Some(ref map) => Some(encrypt_headers_map(&self.encryption, map)?),
            None => existing
                .as_ref()
                .and_then(|p| p.custom_headers_json.clone()),
        };

        let is_dyn = req.is_dynamic_auth.unwrap_or(false);
        let dyn_url = req.dynamic_auth_url.clone();
        let dyn_method = req
            .dynamic_auth_method
            .unwrap_or(DynamicAuthMethod::Post)
            .as_str()
            .to_string();
        let dyn_payload_type = req
            .dynamic_auth_payload_type
            .unwrap_or(DynamicAuthPayloadType::Json)
            .as_str()
            .to_string();
        let dyn_payload_loc = req
            .dynamic_auth_payload_location
            .unwrap_or(DynamicAuthPayloadLocation::Body)
            .as_str()
            .to_string();
        let dyn_token_path = req.dynamic_auth_token_extraction_path.clone();
        let dyn_keywords = req
            .dynamic_auth_invalidation_keywords
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| DEFAULT_INVALIDATION_KEYWORDS.to_string());

        let dyn_payload = merge_dynamic_payload(
            &self.encryption,
            req.dynamic_auth_payload.as_deref(),
            existing
                .as_ref()
                .and_then(|p| p.dynamic_auth_payload.as_deref()),
        )?;

        if let Some(p) = existing {
            sqlx::query(
                r#"
                UPDATE api_providers
                SET name = $1, base_url = $2, authentication_type = $3, api_key_location = $4,
                    api_key_name = $5, api_key_value = $6, custom_headers_json = $7,
                    is_exportable = TRUE, enabled = TRUE,
                    is_dynamic_auth = $8, dynamic_auth_url = $9, dynamic_auth_method = $10,
                    dynamic_auth_payload = $11, dynamic_auth_payload_type = $12,
                    dynamic_auth_payload_location = $13, dynamic_auth_token_extraction_path = $14,
                    dynamic_auth_invalidation_keywords = $15,
                    secondary_api_key_name = $16, secondary_api_key_value = $17,
                    secondary_api_key_location = $18, updated_at = NOW()
                WHERE id = $19 AND tenant_id = $20
                "#,
            )
            .bind(&name)
            .bind(&base_url)
            .bind(&auth_type)
            .bind(&key_loc)
            .bind(&key_name)
            .bind(&api_key_value)
            .bind(&custom_headers_json)
            .bind(is_dyn)
            .bind(&dyn_url)
            .bind(&dyn_method)
            .bind(&dyn_payload)
            .bind(&dyn_payload_type)
            .bind(&dyn_payload_loc)
            .bind(&dyn_token_path)
            .bind(&dyn_keywords)
            .bind(&sec_name)
            .bind(&sec_value)
            .bind(&sec_loc)
            .bind(p.id)
            .bind(tenant_id)
            .execute(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?;
            Ok(p.id)
        } else {
            let new_id: i64 = sqlx::query_scalar(
                r#"
                INSERT INTO api_providers (
                    tenant_id, code, enabled, created_at, updated_at,
                    name, base_url, authentication_type, api_key_location, api_key_name,
                    api_key_value, custom_headers_json, is_exportable,
                    is_dynamic_auth, dynamic_auth_url, dynamic_auth_method,
                    dynamic_auth_payload, dynamic_auth_payload_type, dynamic_auth_payload_location,
                    dynamic_auth_token_extraction_path, dynamic_auth_invalidation_keywords,
                    secondary_api_key_name, secondary_api_key_value, secondary_api_key_location
                )
                VALUES (
                    $1, $2, TRUE, NOW(), NOW(),
                    $3, $4, $5, $6, $7,
                    $8, $9, TRUE,
                    $10, $11, $12,
                    $13, $14, $15,
                    $16, $17,
                    $18, $19, $20
                )
                RETURNING id
                "#,
            )
            .bind(tenant_id)
            .bind(&code)
            .bind(&name)
            .bind(&base_url)
            .bind(&auth_type)
            .bind(&key_loc)
            .bind(&key_name)
            .bind(&api_key_value)
            .bind(&custom_headers_json)
            .bind(is_dyn)
            .bind(&dyn_url)
            .bind(&dyn_method)
            .bind(&dyn_payload)
            .bind(&dyn_payload_type)
            .bind(&dyn_payload_loc)
            .bind(&dyn_token_path)
            .bind(&dyn_keywords)
            .bind(&sec_name)
            .bind(&sec_value)
            .bind(&sec_loc)
            .fetch_one(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?;
            Ok(new_id)
        }
    }

    async fn upsert_tool(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        tenant_id: &str,
        provider_id: i64,
        tool_code: &str,
        req: &ImportApiToolRequest,
    ) -> Result<(), AppError> {
        let existing_id: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM api_tools WHERE code = $1 AND provider_id = $2 AND tenant_id = $3 LIMIT 1",
        )
        .bind(tool_code)
        .bind(provider_id)
        .bind(tenant_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(AppError::from_sqlx)?;

        let cleaned_desc = clean_description(req.description.as_deref());
        let http_method = req
            .http_method
            .unwrap_or(HttpMethod::Get)
            .as_str()
            .to_string();

        let tool_id = if let Some(tid) = existing_id {
            sqlx::query(
                r#"
                UPDATE api_tools
                SET name = $1, description = $2, endpoint_path = $3, http_method = $4,
                    body_payload_template = $5, enabled = TRUE, healthy = TRUE,
                    is_exportable = TRUE, updated_at = NOW()
                WHERE id = $6 AND tenant_id = $7
                "#,
            )
            .bind(&req.name)
            .bind(&cleaned_desc)
            .bind(&req.endpoint_path)
            .bind(&http_method)
            .bind(&req.body_payload_template)
            .bind(tid)
            .bind(tenant_id)
            .execute(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?;

            sqlx::query("DELETE FROM tool_parameters WHERE api_tool_id = $1 AND tenant_id = $2")
                .bind(tid)
                .bind(tenant_id)
                .execute(&mut **tx)
                .await
                .map_err(AppError::from_sqlx)?;

            tid
        } else {
            sqlx::query_scalar(
                r#"
                INSERT INTO api_tools (
                    tenant_id, code, enabled, created_at, updated_at,
                    name, description, provider_id, endpoint_path, http_method,
                    healthy, body_payload_template, is_exportable
                )
                VALUES ($1, $2, TRUE, NOW(), NOW(), $3, $4, $5, $6, $7, TRUE, $8, TRUE)
                RETURNING id
                "#,
            )
            .bind(tenant_id)
            .bind(tool_code)
            .bind(&req.name)
            .bind(&cleaned_desc)
            .bind(provider_id)
            .bind(&req.endpoint_path)
            .bind(&http_method)
            .bind(&req.body_payload_template)
            .fetch_one(&mut **tx)
            .await
            .map_err(AppError::from_sqlx)?
        };

        if let Some(ref params) = req.parameters {
            for p in params {
                let pcode = Uuid::new_v4().to_string();
                let pdesc = clean_description(p.description.as_deref());
                let ptype = p
                    .param_type
                    .unwrap_or(ParameterType::String)
                    .as_str()
                    .to_string();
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
                .bind(&pcode)
                .bind(&p.name)
                .bind(&ptype)
                .bind(&pdesc)
                .bind(p.required)
                .bind(&p.default_value)
                .bind(tool_id)
                .execute(&mut **tx)
                .await
                .map_err(AppError::from_sqlx)?;
            }
        }

        Ok(())
    }
}

fn encrypt_headers_map(
    encryption: &EncryptionService,
    map: &BTreeMap<String, String>,
) -> Result<String, AppError> {
    let mut enc = BTreeMap::new();
    for (k, v) in map {
        if v.trim().is_empty() {
            enc.insert(k.clone(), v.clone());
        } else {
            enc.insert(
                k.clone(),
                encryption
                    .encrypt(v)
                    .map_err(|e| AppError::Internal(e.to_string()))?,
            );
        }
    }
    serde_json::to_string(&enc).map_err(|e| AppError::Internal(e.to_string()))
}

fn merge_dynamic_payload(
    encryption: &EncryptionService,
    incoming: Option<&str>,
    existing: Option<&str>,
) -> Result<Option<String>, AppError> {
    let Some(raw) = incoming else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Ok(Some(raw.to_string()));
    }
    let Ok(Value::Object(in_map)) = serde_json::from_str::<Value>(raw) else {
        return Ok(Some(raw.to_string()));
    };

    let existing_map: Map<String, Value> = existing
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();

    let mut out = Map::with_capacity(in_map.len());
    for (k, v) in in_map {
        match v {
            Value::String(ref s) if s == MASKED_DYNAMIC_AUTH => {
                if let Some(prev) = existing_map.get(&k) {
                    out.insert(k, prev.clone());
                } else {
                    out.insert(k, Value::String(String::new()));
                }
            }
            Value::String(s) if !s.trim().is_empty() => {
                let enc = encryption
                    .encrypt(&s)
                    .map_err(|e| AppError::Internal(e.to_string()))?;
                out.insert(k, Value::String(enc));
            }
            other => {
                out.insert(k, other);
            }
        }
    }

    serde_json::to_string(&out)
        .map(Some)
        .map_err(|e| AppError::Internal(e.to_string()))
}
