use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::PgPool;
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::crypto::EncryptionService;
use crate::db::models::{
    ApiKeyLocation, ApiProvider, AuthenticationType, DynamicAuthMethod, DynamicAuthPayloadLocation,
    DynamicAuthPayloadType,
};
use crate::error::AppError;
use crate::services::quota::QuotaService;
use crate::services::tool_cache::ToolCacheManager;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiProviderRequest {
    pub name: Option<String>,
    pub code: Option<String>,
    pub base_url: Option<String>,
    pub authentication_type: Option<AuthenticationType>,
    pub api_key_location: Option<ApiKeyLocation>,
    pub api_key_name: Option<String>,
    pub api_key_value: Option<String>,
    pub is_exportable: Option<bool>,
    pub custom_headers: Option<BTreeMap<String, String>>,
    pub is_dynamic_auth: Option<bool>,
    pub dynamic_auth_url: Option<String>,
    pub dynamic_auth_method: Option<DynamicAuthMethod>,
    pub dynamic_auth_payload: Option<String>,
    pub dynamic_auth_payload_type: Option<DynamicAuthPayloadType>,
    pub dynamic_auth_payload_location: Option<DynamicAuthPayloadLocation>,
    pub dynamic_auth_token_extraction_path: Option<String>,
    pub dynamic_auth_invalidation_keywords: Option<String>,
    pub is_oauth2: Option<bool>,
    pub oauth2_client_id: Option<String>,
    pub oauth2_client_secret: Option<String>,
    pub oauth2_authorization_url: Option<String>,
    pub oauth2_token_url: Option<String>,
    pub oauth2_scopes: Option<String>,
    pub oauth2_redirect_uri: Option<String>,
    pub oauth_preset_id: Option<String>,
    pub oauth_connection_config: Option<BTreeMap<String, String>>,
    pub secondary_api_key_name: Option<String>,
    pub secondary_api_key_value: Option<String>,
    pub secondary_api_key_location: Option<ApiKeyLocation>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiProviderResponse {
    pub id: i64,
    pub name: Option<String>,
    pub code: Option<String>,
    pub base_url: String,
    pub authentication_type: Option<String>,
    pub api_key_location: Option<String>,
    pub api_key_name: Option<String>,
    pub is_exportable: bool,
    pub custom_headers: BTreeMap<String, String>,
    pub is_dynamic_auth: bool,
    pub dynamic_auth_url: Option<String>,
    pub dynamic_auth_method: Option<String>,
    pub dynamic_auth_payload: Option<String>,
    pub dynamic_auth_payload_type: Option<String>,
    pub dynamic_auth_payload_location: Option<String>,
    pub dynamic_auth_token_extraction_path: Option<String>,
    pub dynamic_auth_invalidation_keywords: Option<String>,
    pub is_oauth2: bool,
    pub oauth2_client_id: Option<String>,
    pub oauth2_authorization_url: Option<String>,
    pub oauth2_token_url: Option<String>,
    pub oauth2_scopes: Option<String>,
    pub oauth2_redirect_uri: Option<String>,
    pub oauth_preset_id: Option<String>,
    pub oauth_connection_config: BTreeMap<String, String>,
    pub secondary_api_key_name: Option<String>,
    pub secondary_api_key_location: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderToolsStatusResponse {
    pub provider_id: i64,
    pub provider_name: Option<String>,
    pub affected_tools: usize,
    pub enabled: bool,
}

#[derive(Clone)]
pub struct ApiProviderService {
    db: PgPool,
    encryption: EncryptionService,
    quota: QuotaService,
    tool_cache: ToolCacheManager,
}

impl ApiProviderService {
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

    pub async fn list_providers(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<ApiProviderResponse>, AppError> {
        let rows = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE tenant_id = $1 ORDER BY id ASC",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(rows.into_iter().map(to_response).collect())
    }

    pub async fn get_provider(
        &self,
        tenant_id: &str,
        id: i64,
    ) -> Result<ApiProviderResponse, AppError> {
        let row = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Provider not found with id: {id}")))?;

        Ok(to_response(row))
    }

    pub async fn create_provider(
        &self,
        tenant_id: &str,
        req: ApiProviderRequest,
    ) -> Result<ApiProviderResponse, AppError> {
        self.quota.check_provider_quota(tenant_id, 1).await?;

        let code = req
            .code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let base_url = req
            .base_url
            .ok_or_else(|| AppError::BadRequest("baseUrl is required".to_string()))?;

        let enc_api_key = self
            .encryption
            .encrypt_opt(req.api_key_value.as_deref())
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let enc_oauth_secret = self
            .encryption
            .encrypt_opt(req.oauth2_client_secret.as_deref())
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let enc_secondary_key = self
            .encryption
            .encrypt_opt(req.secondary_api_key_value.as_deref())
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let custom_headers_json = req
            .custom_headers
            .as_ref()
            .filter(|m| !m.is_empty())
            .map(|m| encrypt_btree_map(&self.encryption, m))
            .transpose()?;

        let oauth_conn_json = req
            .oauth_connection_config
            .as_ref()
            .filter(|m| !m.is_empty())
            .map(|m| encrypt_btree_map(&self.encryption, m))
            .transpose()?;

        let dyn_payload = req
            .dynamic_auth_payload
            .as_deref()
            .map(|raw| encrypt_map_json_string(&self.encryption, raw))
            .transpose()?;

        let row = sqlx::query_as::<_, ApiProvider>(
            r#"
            INSERT INTO api_providers (
                tenant_id, code, enabled, created_at, updated_at,
                name, base_url, authentication_type, api_key_location, api_key_name,
                custom_headers_json, api_key_value, is_exportable,
                is_dynamic_auth, dynamic_auth_url, dynamic_auth_method, dynamic_auth_payload,
                dynamic_auth_payload_type, dynamic_auth_payload_location,
                dynamic_auth_token_extraction_path, dynamic_auth_invalidation_keywords,
                is_oauth2, oauth2_client_id, oauth2_client_secret, oauth2_authorization_url,
                oauth2_token_url, oauth2_scopes, oauth2_redirect_uri,
                oauth_preset_id, oauth_connection_config_json,
                secondary_api_key_name, secondary_api_key_value, secondary_api_key_location
            )
            VALUES (
                $1, $2, TRUE, NOW(), NOW(),
                $3, $4, $5, $6, $7,
                $8, $9, $10,
                $11, $12, $13, $14,
                $15, $16,
                $17, $18,
                $19, $20, $21, $22,
                $23, $24, $25,
                $26, $27,
                $28, $29, $30
            )
            RETURNING *
            "#,
        )
        .bind(tenant_id)
        .bind(&code)
        .bind(&req.name)
        .bind(&base_url)
        .bind(req.authentication_type.map(|a| a.as_str().to_string()))
        .bind(req.api_key_location.map(|l| l.as_str().to_string()))
        .bind(&req.api_key_name)
        .bind(&custom_headers_json)
        .bind(&enc_api_key)
        .bind(req.is_exportable.unwrap_or(false))
        .bind(req.is_dynamic_auth.unwrap_or(false))
        .bind(&req.dynamic_auth_url)
        .bind(req.dynamic_auth_method.map(|m| m.as_str().to_string()))
        .bind(&dyn_payload)
        .bind(
            req.dynamic_auth_payload_type
                .map(|t| t.as_str().to_string()),
        )
        .bind(
            req.dynamic_auth_payload_location
                .map(|l| l.as_str().to_string()),
        )
        .bind(&req.dynamic_auth_token_extraction_path)
        .bind(&req.dynamic_auth_invalidation_keywords)
        .bind(req.is_oauth2.unwrap_or(false))
        .bind(&req.oauth2_client_id)
        .bind(&enc_oauth_secret)
        .bind(&req.oauth2_authorization_url)
        .bind(&req.oauth2_token_url)
        .bind(&req.oauth2_scopes)
        .bind(&req.oauth2_redirect_uri)
        .bind(&req.oauth_preset_id)
        .bind(&oauth_conn_json)
        .bind(&req.secondary_api_key_name)
        .bind(&enc_secondary_key)
        .bind(
            req.secondary_api_key_location
                .map(|l| l.as_str().to_string()),
        )
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(to_response(row))
    }

    pub async fn update_provider(
        &self,
        tenant_id: &str,
        id: i64,
        req: ApiProviderRequest,
    ) -> Result<ApiProviderResponse, AppError> {
        let mut cur = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Provider not found with id: {id}")))?;

        if let Some(name) = req.name {
            cur.name = Some(name);
        }
        if let Some(code) = req.code {
            cur.code = Some(code);
        }
        if let Some(base_url) = req.base_url {
            cur.base_url = base_url;
        }
        if let Some(at) = req.authentication_type {
            cur.authentication_type = Some(at.as_str().to_string());
        }
        if let Some(loc) = req.api_key_location {
            cur.api_key_location = Some(loc.as_str().to_string());
        }
        if let Some(kname) = req.api_key_name {
            cur.api_key_name = Some(kname);
        }
        if let Some(ref kval) = req.api_key_value {
            if !kval.is_empty() {
                cur.api_key_value = Some(
                    self.encryption
                        .encrypt(kval)
                        .map_err(|e| AppError::Internal(e.to_string()))?,
                );
            }
        }
        if let Some(exp) = req.is_exportable {
            cur.is_exportable = exp;
        }
        if let Some(ref headers) = req.custom_headers {
            cur.custom_headers_json = if headers.is_empty() {
                None
            } else {
                Some(encrypt_btree_map(&self.encryption, headers)?)
            };
        }
        if let Some(dyn_auth) = req.is_dynamic_auth {
            cur.is_dynamic_auth = dyn_auth;
        }
        if let Some(u) = req.dynamic_auth_url {
            cur.dynamic_auth_url = Some(u);
        }
        if let Some(m) = req.dynamic_auth_method {
            cur.dynamic_auth_method = Some(m.as_str().to_string());
        }
        if let Some(ref payload) = req.dynamic_auth_payload {
            cur.dynamic_auth_payload = Some(encrypt_map_json_string(&self.encryption, payload)?);
        }
        if let Some(pt) = req.dynamic_auth_payload_type {
            cur.dynamic_auth_payload_type = Some(pt.as_str().to_string());
        }
        if let Some(pl) = req.dynamic_auth_payload_location {
            cur.dynamic_auth_payload_location = Some(pl.as_str().to_string());
        }
        if let Some(ep) = req.dynamic_auth_token_extraction_path {
            cur.dynamic_auth_token_extraction_path = Some(ep);
        }
        if let Some(kw) = req.dynamic_auth_invalidation_keywords {
            cur.dynamic_auth_invalidation_keywords = Some(kw);
        }
        if let Some(iso2) = req.is_oauth2 {
            cur.is_oauth2 = iso2;
        }
        if let Some(cid) = req.oauth2_client_id {
            cur.oauth2_client_id = Some(cid);
        }
        if let Some(ref cs) = req.oauth2_client_secret {
            if !cs.is_empty() {
                cur.oauth2_client_secret = Some(
                    self.encryption
                        .encrypt(cs)
                        .map_err(|e| AppError::Internal(e.to_string()))?,
                );
            }
        }
        if let Some(au) = req.oauth2_authorization_url {
            cur.oauth2_authorization_url = Some(au);
        }
        if let Some(tu) = req.oauth2_token_url {
            cur.oauth2_token_url = Some(tu);
        }
        if let Some(sc) = req.oauth2_scopes {
            cur.oauth2_scopes = Some(sc);
        }
        if let Some(ru) = req.oauth2_redirect_uri {
            cur.oauth2_redirect_uri = Some(ru);
        }
        if let Some(pid) = req.oauth_preset_id {
            cur.oauth_preset_id = Some(pid);
        }
        if let Some(ref cfg) = req.oauth_connection_config {
            cur.oauth_connection_config_json = if cfg.is_empty() {
                None
            } else {
                Some(encrypt_btree_map(&self.encryption, cfg)?)
            };
        }
        if let Some(sn) = req.secondary_api_key_name {
            cur.secondary_api_key_name = Some(sn);
        }
        if let Some(ref sv) = req.secondary_api_key_value {
            if !sv.is_empty() {
                cur.secondary_api_key_value = Some(
                    self.encryption
                        .encrypt(sv)
                        .map_err(|e| AppError::Internal(e.to_string()))?,
                );
            }
        }
        if let Some(sl) = req.secondary_api_key_location {
            cur.secondary_api_key_location = Some(sl.as_str().to_string());
        }

        let updated = sqlx::query_as::<_, ApiProvider>(
            r#"
            UPDATE api_providers
            SET name = $1, code = $2, base_url = $3, authentication_type = $4,
                api_key_location = $5, api_key_name = $6, api_key_value = $7,
                is_exportable = $8, custom_headers_json = $9,
                is_dynamic_auth = $10, dynamic_auth_url = $11, dynamic_auth_method = $12,
                dynamic_auth_payload = $13, dynamic_auth_payload_type = $14,
                dynamic_auth_payload_location = $15, dynamic_auth_token_extraction_path = $16,
                dynamic_auth_invalidation_keywords = $17,
                is_oauth2 = $18, oauth2_client_id = $19, oauth2_client_secret = $20,
                oauth2_authorization_url = $21, oauth2_token_url = $22, oauth2_scopes = $23,
                oauth2_redirect_uri = $24, oauth_preset_id = $25, oauth_connection_config_json = $26,
                secondary_api_key_name = $27, secondary_api_key_value = $28,
                secondary_api_key_location = $29, updated_at = NOW()
            WHERE id = $30 AND tenant_id = $31
            RETURNING *
            "#,
        )
        .bind(&cur.name)
        .bind(&cur.code)
        .bind(&cur.base_url)
        .bind(&cur.authentication_type)
        .bind(&cur.api_key_location)
        .bind(&cur.api_key_name)
        .bind(&cur.api_key_value)
        .bind(cur.is_exportable)
        .bind(&cur.custom_headers_json)
        .bind(cur.is_dynamic_auth)
        .bind(&cur.dynamic_auth_url)
        .bind(&cur.dynamic_auth_method)
        .bind(&cur.dynamic_auth_payload)
        .bind(&cur.dynamic_auth_payload_type)
        .bind(&cur.dynamic_auth_payload_location)
        .bind(&cur.dynamic_auth_token_extraction_path)
        .bind(&cur.dynamic_auth_invalidation_keywords)
        .bind(cur.is_oauth2)
        .bind(&cur.oauth2_client_id)
        .bind(&cur.oauth2_client_secret)
        .bind(&cur.oauth2_authorization_url)
        .bind(&cur.oauth2_token_url)
        .bind(&cur.oauth2_scopes)
        .bind(&cur.oauth2_redirect_uri)
        .bind(&cur.oauth_preset_id)
        .bind(&cur.oauth_connection_config_json)
        .bind(&cur.secondary_api_key_name)
        .bind(&cur.secondary_api_key_value)
        .bind(&cur.secondary_api_key_location)
        .bind(id)
        .bind(tenant_id)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(to_response(updated))
    }

    pub async fn delete_provider(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM api_providers WHERE id = $1 AND tenant_id = $2")
                .bind(id)
                .bind(tenant_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(AppError::from_sqlx)?;

        if exists.is_none() {
            return Err(AppError::NotFound(format!(
                "Provider not found with id: {id}"
            )));
        }

        sqlx::query(
            "UPDATE tool_execution_logs SET api_tool_id = NULL WHERE tenant_id = $1 AND api_tool_id IN (SELECT id FROM api_tools WHERE provider_id = $2 AND tenant_id = $1)",
        )
        .bind(tenant_id)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        sqlx::query("DELETE FROM api_providers WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::from_sqlx)?;

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;
        Ok(())
    }

    pub async fn update_provider_tools_status(
        &self,
        tenant_id: &str,
        id: i64,
        enabled: bool,
    ) -> Result<ProviderToolsStatusResponse, AppError> {
        let mut tx = self.db.begin().await.map_err(AppError::from_sqlx)?;

        let provider = sqlx::query_as::<_, ApiProvider>(
            "UPDATE api_providers SET enabled = $1, updated_at = NOW() WHERE id = $2 AND tenant_id = $3 RETURNING *",
        )
        .bind(enabled)
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Provider not found with id: {id}")))?;

        let res = sqlx::query(
            "UPDATE api_tools SET enabled = $1, healthy = $1, updated_at = NOW() WHERE provider_id = $2 AND tenant_id = $3",
        )
        .bind(enabled)
        .bind(id)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from_sqlx)?;

        tx.commit().await.map_err(AppError::from_sqlx)?;
        self.tool_cache.refresh_cache(tenant_id).await?;

        Ok(ProviderToolsStatusResponse {
            provider_id: id,
            provider_name: provider.name,
            affected_tools: res.rows_affected() as usize,
            enabled,
        })
    }
}

fn encrypt_btree_map(
    encryption: &EncryptionService,
    map: &BTreeMap<String, String>,
) -> Result<String, AppError> {
    let mut enc_map = BTreeMap::new();
    for (k, v) in map {
        if v.trim().is_empty() {
            enc_map.insert(k.clone(), v.clone());
        } else {
            let encrypted = encryption
                .encrypt(v)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            enc_map.insert(k.clone(), encrypted);
        }
    }
    serde_json::to_string(&enc_map).map_err(|e| AppError::Internal(e.to_string()))
}

fn encrypt_map_json_string(encryption: &EncryptionService, raw: &str) -> Result<String, AppError> {
    if raw.trim().is_empty() {
        return Ok(raw.to_string());
    }
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return Ok(raw.to_string());
    };
    let mut out = Map::with_capacity(map.len());
    for (k, v) in map {
        match v {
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
    serde_json::to_string(&out).map_err(|e| AppError::Internal(e.to_string()))
}

fn redact_map_json(raw: Option<&str>) -> BTreeMap<String, String> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return BTreeMap::new();
    };
    let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(text) else {
        return BTreeMap::new();
    };
    map.into_iter()
        .map(|(k, v)| {
            let redacted = if v.trim().is_empty() {
                v
            } else {
                "generic_text".to_string()
            };
            (k, redacted)
        })
        .collect()
}

fn redact_dynamic_auth_payload(raw: Option<&str>) -> Option<String> {
    let text = raw?;
    if text.trim().is_empty() {
        return Some(text.to_string());
    }
    let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(text) else {
        return Some(text.to_string());
    };
    let redacted: BTreeMap<String, String> = map
        .into_iter()
        .map(|(k, v)| {
            let r = if v.trim().is_empty() {
                v
            } else {
                "generic_text".to_string()
            };
            (k, r)
        })
        .collect();
    serde_json::to_string(&redacted).ok()
}

fn to_response(p: ApiProvider) -> ApiProviderResponse {
    ApiProviderResponse {
        id: p.id,
        name: p.name,
        code: p.code,
        base_url: p.base_url,
        authentication_type: p.authentication_type,
        api_key_location: p.api_key_location,
        api_key_name: p.api_key_name,
        is_exportable: p.is_exportable,
        custom_headers: redact_map_json(p.custom_headers_json.as_deref()),
        is_dynamic_auth: p.is_dynamic_auth,
        dynamic_auth_url: p.dynamic_auth_url,
        dynamic_auth_method: p.dynamic_auth_method,
        dynamic_auth_payload: redact_dynamic_auth_payload(p.dynamic_auth_payload.as_deref()),
        dynamic_auth_payload_type: p.dynamic_auth_payload_type,
        dynamic_auth_payload_location: p.dynamic_auth_payload_location,
        dynamic_auth_token_extraction_path: p.dynamic_auth_token_extraction_path,
        dynamic_auth_invalidation_keywords: p.dynamic_auth_invalidation_keywords,
        is_oauth2: p.is_oauth2,
        oauth2_client_id: p.oauth2_client_id,
        oauth2_authorization_url: p.oauth2_authorization_url,
        oauth2_token_url: p.oauth2_token_url,
        oauth2_scopes: p.oauth2_scopes,
        oauth2_redirect_uri: p.oauth2_redirect_uri,
        oauth_preset_id: p.oauth_preset_id,
        oauth_connection_config: redact_map_json(p.oauth_connection_config_json.as_deref()),
        secondary_api_key_name: p.secondary_api_key_name,
        secondary_api_key_location: p.secondary_api_key_location,
    }
}
