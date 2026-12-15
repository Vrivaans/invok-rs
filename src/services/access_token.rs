use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashSet;
use uuid::Uuid;

use crate::crypto::{sha256_hex, EncryptionService};
use crate::db::models::AccessToken;
use crate::error::AppError;
use crate::middleware::context::TokenScope;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStatusResponse {
    pub exists: bool,
    pub masked_token: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegenerateTokenResponse {
    pub bridge_token: String,
    pub warning: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessTokenResponse {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub masked_token: String,
    pub admin: bool,
    pub read_only: bool,
    pub allowed_tool_codes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub expired: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessTokenSecretResponse {
    pub token: AccessTokenResponse,
    pub raw_token: String,
    pub warning: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccessTokenRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub admin: Option<bool>,
    pub read_only: Option<bool>,
    pub allowed_tool_codes: Option<Vec<String>>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccessTokenRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub admin: Option<bool>,
    pub read_only: Option<bool>,
    pub allowed_tool_codes: Option<Vec<String>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub clear_expiration: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmImportSettingResponse {
    pub allow_llm_import: bool,
}

pub enum TokenValidationOutcome {
    Valid {
        tenant_id: String,
        scope: TokenScope,
    },
    Expired,
    Invalid,
}

#[derive(Clone)]
pub struct AccessTokenService {
    db: PgPool,
    encryption: EncryptionService,
}

impl AccessTokenService {
    pub fn new(db: PgPool, encryption: EncryptionService) -> Self {
        Self { db, encryption }
    }

    pub fn build_raw_token(tenant_id: &str) -> String {
        format!("{tenant_id}_{}{}a2", Uuid::new_v4(), Uuid::new_v4())
    }

    pub async fn generate_primary_token(&self, tenant_id: &str) -> Result<String, AppError> {
        let raw_token = Self::build_raw_token(tenant_id);
        let encrypted = self
            .encryption
            .encrypt(&raw_token)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let token_hash = sha256_hex(&raw_token);

        sqlx::query(
            r#"
            INSERT INTO access_tokens (
                tenant_id, name, description, encrypted_token, token_hash,
                is_admin, read_only, allowed_tool_codes, created_at
            )
            VALUES ($1, 'Principal (Admin)', 'Token principal del administrador del tenant', $2, $3, TRUE, FALSE, NULL, NOW())
            "#,
        )
        .bind(tenant_id)
        .bind(&encrypted)
        .bind(&token_hash)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(raw_token)
    }

    pub async fn get_status(&self, tenant_id: &str) -> Result<TokenStatusResponse, AppError> {
        let primary = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE tenant_id = $1 AND is_admin = TRUE ORDER BY created_at ASC LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let chosen = match primary {
            Some(tok) => Some(tok),
            None => sqlx::query_as::<_, AccessToken>(
                "SELECT * FROM access_tokens WHERE tenant_id = $1 ORDER BY created_at ASC LIMIT 1",
            )
            .bind(tenant_id)
            .fetch_optional(&self.db)
            .await
            .map_err(AppError::from_sqlx)?,
        };

        match chosen {
            Some(tok) => Ok(TokenStatusResponse {
                exists: true,
                masked_token: Some(EncryptionService::mask_encrypted(&tok.encrypted_token)),
                created_at: Some(tok.created_at),
                last_used_at: tok.last_used_at,
            }),
            None => Ok(TokenStatusResponse {
                exists: false,
                masked_token: None,
                created_at: None,
                last_used_at: None,
            }),
        }
    }

    pub async fn regenerate_primary_token(
        &self,
        tenant_id: &str,
    ) -> Result<RegenerateTokenResponse, AppError> {
        let raw_token = Self::build_raw_token(tenant_id);
        let encrypted = self
            .encryption
            .encrypt(&raw_token)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let token_hash = sha256_hex(&raw_token);

        let existing = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE tenant_id = $1 AND is_admin = TRUE ORDER BY created_at ASC LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        if let Some(tok) = existing {
            sqlx::query(
                "UPDATE access_tokens SET encrypted_token = $1, token_hash = $2 WHERE id = $3 AND tenant_id = $4",
            )
            .bind(&encrypted)
            .bind(&token_hash)
            .bind(tok.id)
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        } else {
            sqlx::query(
                r#"
                INSERT INTO access_tokens (
                    tenant_id, name, description, encrypted_token, token_hash,
                    is_admin, read_only, allowed_tool_codes, created_at
                )
                VALUES ($1, 'Principal (Admin)', 'Token principal del administrador del tenant', $2, $3, TRUE, FALSE, NULL, NOW())
                "#,
            )
            .bind(tenant_id)
            .bind(&encrypted)
            .bind(&token_hash)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        }

        Ok(RegenerateTokenResponse {
            bridge_token: raw_token,
            warning: "Save this token securely — it will never be shown again. If your MCP bridge was using the previous token, update it now.".to_string(),
        })
    }

    pub async fn list_tokens(&self, tenant_id: &str) -> Result<Vec<AccessTokenResponse>, AppError> {
        let rows = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE tenant_id = $1 ORDER BY created_at ASC",
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let now = Utc::now();
        Ok(rows.into_iter().map(|r| to_response(r, now)).collect())
    }

    pub async fn create_token(
        &self,
        tenant_id: &str,
        req: CreateAccessTokenRequest,
    ) -> Result<AccessTokenSecretResponse, AppError> {
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::BadRequest("Token name is required.".to_string()))?;

        let truncated_name: String = name.chars().take(120).collect();
        let description = req
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let now = Utc::now();
        if let Some(exp) = req.expires_at {
            if exp <= now {
                return Err(AppError::BadRequest(
                    "Token expiration date must be in the future.".to_string(),
                ));
            }
        }

        let admin = req.admin.unwrap_or(false);
        let read_only = req.read_only.unwrap_or(false);
        let allowed_codes = normalize_allowed_codes(req.allowed_tool_codes);
        let allowed_json = serialize_allowed_codes(&allowed_codes);

        let raw_token = Self::build_raw_token(tenant_id);
        let encrypted = self
            .encryption
            .encrypt(&raw_token)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let token_hash = sha256_hex(&raw_token);

        let row = sqlx::query_as::<_, AccessToken>(
            r#"
            INSERT INTO access_tokens (
                tenant_id, name, description, encrypted_token, token_hash,
                is_admin, read_only, allowed_tool_codes, created_at, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW(), $9)
            RETURNING *
            "#,
        )
        .bind(tenant_id)
        .bind(&truncated_name)
        .bind(&description)
        .bind(&encrypted)
        .bind(&token_hash)
        .bind(admin)
        .bind(read_only)
        .bind(&allowed_json)
        .bind(req.expires_at)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(AccessTokenSecretResponse {
            token: to_response(row, Utc::now()),
            raw_token,
            warning: "Save this token securely — it will never be shown again. If your MCP client was using a previous secret for this token, update it now.".to_string(),
        })
    }

    pub async fn update_token(
        &self,
        tenant_id: &str,
        id: i64,
        req: UpdateAccessTokenRequest,
    ) -> Result<AccessTokenResponse, AppError> {
        let mut existing = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Access token not found: {id}")))?;

        if let Some(ref raw_name) = req.name {
            let trimmed = raw_name.trim();
            if trimmed.is_empty() {
                return Err(AppError::BadRequest(
                    "Token name cannot be blank.".to_string(),
                ));
            }
            existing.name = trimmed.chars().take(120).collect();
        }
        if let Some(ref desc) = req.description {
            let trimmed = desc.trim();
            existing.description = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(admin) = req.admin {
            existing.is_admin = admin;
        }
        if let Some(read_only) = req.read_only {
            existing.read_only = read_only;
        }
        if let Some(codes) = req.allowed_tool_codes {
            let normalized = normalize_allowed_codes(Some(codes));
            existing.allowed_tool_codes = serialize_allowed_codes(&normalized);
        }

        if req.clear_expiration.unwrap_or(false) {
            existing.expires_at = None;
        } else if let Some(exp) = req.expires_at {
            if exp <= Utc::now() {
                return Err(AppError::BadRequest(
                    "Token expiration date must be in the future.".to_string(),
                ));
            }
            existing.expires_at = Some(exp);
        }

        let updated = sqlx::query_as::<_, AccessToken>(
            r#"
            UPDATE access_tokens
            SET name = $1, description = $2, is_admin = $3, read_only = $4,
                allowed_tool_codes = $5, expires_at = $6
            WHERE id = $7 AND tenant_id = $8
            RETURNING *
            "#,
        )
        .bind(&existing.name)
        .bind(&existing.description)
        .bind(existing.is_admin)
        .bind(existing.read_only)
        .bind(&existing.allowed_tool_codes)
        .bind(existing.expires_at)
        .bind(id)
        .bind(tenant_id)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(to_response(updated, Utc::now()))
    }

    pub async fn regenerate_token_by_id(
        &self,
        tenant_id: &str,
        id: i64,
    ) -> Result<AccessTokenSecretResponse, AppError> {
        let existing = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Access token not found: {id}")))?;

        let raw_token = Self::build_raw_token(tenant_id);
        let encrypted = self
            .encryption
            .encrypt(&raw_token)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let token_hash = sha256_hex(&raw_token);

        let updated = sqlx::query_as::<_, AccessToken>(
            r#"
            UPDATE access_tokens
            SET encrypted_token = $1, token_hash = $2
            WHERE id = $3 AND tenant_id = $4
            RETURNING *
            "#,
        )
        .bind(&encrypted)
        .bind(&token_hash)
        .bind(existing.id)
        .bind(tenant_id)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(AccessTokenSecretResponse {
            token: to_response(updated, Utc::now()),
            raw_token,
            warning: "Save this token securely — it will never be shown again. If your MCP client was using a previous secret for this token, update it now.".to_string(),
        })
    }

    pub async fn delete_token(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        let res = sqlx::query("DELETE FROM access_tokens WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;

        if res.rows_affected() == 0 {
            return Err(AppError::NotFound(format!("Access token not found: {id}")));
        }
        Ok(())
    }

    pub async fn validate_token_detailed(&self, raw_token: &str) -> TokenValidationOutcome {
        let token_hash = sha256_hex(raw_token);
        let row = sqlx::query_as::<_, AccessToken>(
            "SELECT * FROM access_tokens WHERE token_hash = $1 LIMIT 1",
        )
        .bind(&token_hash)
        .fetch_optional(&self.db)
        .await
        .ok()
        .flatten();

        let stored = match row {
            Some(tok) => tok,
            None => {
                // Fallback scan by tenant prefix for tokens without backfilled hash
                let tenant_prefix = raw_token
                    .split('_')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("00000000-0000-0000-0000-000000000000");

                let candidates = sqlx::query_as::<_, AccessToken>(
                    "SELECT * FROM access_tokens WHERE tenant_id = $1",
                )
                .bind(tenant_prefix)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default();

                let mut matched: Option<AccessToken> = None;
                for c in candidates {
                    if let Ok(dec) = self.encryption.decrypt(&c.encrypted_token) {
                        if dec == raw_token {
                            let _ = sqlx::query(
                                "UPDATE access_tokens SET token_hash = $1 WHERE id = $2 AND tenant_id = $3",
                            )
                            .bind(&token_hash)
                            .bind(c.id)
                            .bind(&c.tenant_id)
                            .execute(&self.db)
                            .await;
                            matched = Some(c);
                            break;
                        }
                    }
                }
                match matched {
                    Some(m) => m,
                    None => return TokenValidationOutcome::Invalid,
                }
            }
        };

        let Ok(decrypted) = self.encryption.decrypt(&stored.encrypted_token) else {
            return TokenValidationOutcome::Invalid;
        };
        if decrypted != raw_token {
            return TokenValidationOutcome::Invalid;
        }

        let now = Utc::now();
        if stored.expires_at.map(|exp| now > exp).unwrap_or(false) {
            return TokenValidationOutcome::Expired;
        }

        let _ = sqlx::query(
            "UPDATE access_tokens SET last_used_at = $1 WHERE id = $2 AND tenant_id = $3",
        )
        .bind(now)
        .bind(stored.id)
        .bind(&stored.tenant_id)
        .execute(&self.db)
        .await;

        let allowed_set: HashSet<String> =
            parse_allowed_codes(stored.allowed_tool_codes.as_deref())
                .into_iter()
                .collect();

        TokenValidationOutcome::Valid {
            tenant_id: stored.tenant_id,
            scope: TokenScope {
                token_id: stored.id,
                token_name: stored.name,
                admin: stored.is_admin,
                read_only: stored.read_only,
                allowed_tool_codes: allowed_set,
            },
        }
    }

    pub async fn is_llm_import_allowed(&self, tenant_id: &str) -> Result<bool, AppError> {
        let allowed = sqlx::query_scalar::<_, bool>(
            "SELECT COALESCE(allow_llm_import, FALSE) FROM admin_credentials WHERE tenant_id = $1 LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .unwrap_or(false);
        Ok(allowed)
    }

    pub async fn set_llm_import_allowed(
        &self,
        tenant_id: &str,
        allowed: bool,
    ) -> Result<bool, AppError> {
        sqlx::query(
            "UPDATE admin_credentials SET allow_llm_import = $1, updated_at = NOW() WHERE tenant_id = $2",
        )
        .bind(allowed)
        .bind(tenant_id)
        .execute(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        if allowed {
            tracing::warn!(
                tenant_id = %tenant_id,
                "Admin explicitly enabled LLM recipe import (invok_import_recipe) for admin tokens"
            );
        } else {
            tracing::info!(
                tenant_id = %tenant_id,
                "Admin disabled LLM recipe import (invok_import_recipe)"
            );
        }

        Ok(allowed)
    }
}

fn normalize_allowed_codes(raw: Option<Vec<String>>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    if let Some(items) = raw {
        for item in items {
            let trimmed = item.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

fn serialize_allowed_codes(codes: &[String]) -> Option<String> {
    if codes.is_empty() {
        None
    } else {
        serde_json::to_string(codes).ok()
    }
}

fn parse_allowed_codes(raw: Option<&str>) -> Vec<String> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(text).unwrap_or_default()
}

fn to_response(row: AccessToken, now: DateTime<Utc>) -> AccessTokenResponse {
    let expired = row.expires_at.map(|exp| now > exp).unwrap_or(false);
    let allowed_tool_codes = parse_allowed_codes(row.allowed_tool_codes.as_deref());
    AccessTokenResponse {
        id: row.id,
        name: row.name,
        description: row.description,
        masked_token: EncryptionService::mask_encrypted(&row.encrypted_token),
        admin: row.is_admin,
        read_only: row.read_only,
        allowed_tool_codes,
        created_at: row.created_at,
        last_used_at: row.last_used_at,
        expires_at: row.expires_at,
        expired,
    }
}
