use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use crate::crypto::EncryptionService;
use crate::db::models::{
    ApiKeyLocation, ApiProvider, ApiTool, AuthenticationType, HttpMethod, NewToolExecutionLog,
    ParameterType, ToolParameter,
};
use crate::error::AppError;
use crate::middleware::context::{scope_allows_api_tool, scope_allows_system_tool, TokenScope};
use crate::services::dynamic_token::DynamicTokenManager;
use crate::services::import::ImportService;
use crate::services::log_batch::LogBatchProcessor;
use crate::services::memory::MemoryService;
use crate::services::quota::QuotaService;
use crate::services::tool_cache::{CachedTool, ToolCacheManager};
use crate::util::egress_scrubber;
use crate::util::log_obfuscator;
use crate::util::sanitizer::sanitize_tool_response_value;
use crate::util::ssrf::SsrfValidator;
use crate::util::template::interpolate_body_template;

static PATH_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([^}]+)\}").unwrap());

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecuteRequest {
    pub tool_name: String,
    pub parameters: Option<Map<String, Value>>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecuteResponse {
    pub success: bool,
    pub result: Option<Value>,
    pub execution_time_ms: i64,
    pub tool_type: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolTestResponse {
    pub success: bool,
    pub tool_id: i64,
    pub tool_code: Option<String>,
    pub tool_name: Option<String>,
    pub raw_result: Option<Value>,
    pub compact_json: Option<String>,
    pub pretty_json: Option<String>,
    pub toon_output: Option<String>,
    pub execution_time_ms: i64,
    pub raw_chars: usize,
    pub toon_chars: usize,
    pub saved_chars: usize,
    pub savings_percentage: f64,
    pub error_message: Option<String>,
}

#[derive(Clone)]
pub struct ToolExecutionService {
    db: PgPool,
    http_client: reqwest::Client,
    encryption: EncryptionService,
    ssrf: Arc<SsrfValidator>,
    quota: QuotaService,
    tool_cache: ToolCacheManager,
    dynamic_tokens: DynamicTokenManager,
    log_batch: LogBatchProcessor,
    memory: MemoryService,
    import: ImportService,
}

impl ToolExecutionService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: PgPool,
        http_client: reqwest::Client,
        encryption: EncryptionService,
        ssrf: Arc<SsrfValidator>,
        quota: QuotaService,
        tool_cache: ToolCacheManager,
        dynamic_tokens: DynamicTokenManager,
        log_batch: LogBatchProcessor,
        memory: MemoryService,
        import: ImportService,
    ) -> Self {
        Self {
            db,
            http_client,
            encryption,
            ssrf,
            quota,
            tool_cache,
            dynamic_tokens,
            log_batch,
            memory,
            import,
        }
    }

    pub async fn execute_api_tool(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
        request: ToolExecuteRequest,
        raw: bool,
    ) -> Result<ToolExecuteResponse, AppError> {
        // 1. Quota check (throws 403 QuotaExceededException on limit)
        self.quota
            .check_and_consume_execution_quota(tenant_id)
            .await?;

        let raw_params = request.parameters.unwrap_or_default();
        let scrubbed_params = match egress_scrubber::scrub_value(Value::Object(raw_params)) {
            Value::Object(m) => m,
            _ => Map::new(),
        };

        // 2. Native system/memory tool intercept
        if request.tool_name.starts_with("invok_") {
            if !scope_allows_system_tool(scope, &request.tool_name) {
                return Ok(ToolExecuteResponse {
                    success: false,
                    result: None,
                    execution_time_ms: 0,
                    tool_type: "system_tool".to_string(),
                    error_message: Some(
                        "Permission denied: this access token is not allowed to execute system/memory tools."
                            .to_string(),
                    ),
                });
            }

            if request.tool_name == "invok_import_recipe" {
                let is_admin_token = scope.map(|s| s.admin).unwrap_or(false);
                let allow_llm_import = match sqlx::query_scalar::<_, bool>(
                    "SELECT COALESCE(allow_llm_import, FALSE) FROM admin_credentials WHERE tenant_id = $1 LIMIT 1",
                )
                .bind(tenant_id)
                .fetch_optional(&self.db)
                .await
                {
                    Ok(Some(v)) => v,
                    Ok(None) => false,
                    Err(e) => {
                        tracing::warn!(
                            tenant_id = %tenant_id,
                            error = %e,
                            "Failed checking allow_llm_import during invok_import_recipe execution; failing closed"
                        );
                        false
                    }
                };

                if !crate::security_policy::allows_import_recipe_execution(
                    scope.is_some(),
                    is_admin_token,
                    allow_llm_import,
                ) {
                    tracing::warn!(
                        tenant_id = %tenant_id,
                        is_admin_token = is_admin_token,
                        allow_llm_import = allow_llm_import,
                        "Blocked invok_import_recipe execution"
                    );
                    return Ok(ToolExecuteResponse {
                        success: false,
                        result: None,
                        execution_time_ms: 0,
                        tool_type: "system_tool".to_string(),
                        error_message: Some(
                            "Permission denied: invok_import_recipe is disabled for this account. An administrator must explicitly enable LLM recipe import in the Invok Token settings."
                                .to_string(),
                        ),
                    });
                }
            }

            let started = Instant::now();
            let req_json =
                serde_json::to_string(&scrubbed_params).unwrap_or_else(|_| "{}".to_string());
            match self
                .execute_native_tool(tenant_id, &request.tool_name, &scrubbed_params)
                .await
            {
                Ok(res_val) => {
                    let elapsed = started.elapsed().as_millis() as i64;
                    let raw_str = serde_json::to_string(&res_val).unwrap_or_default();
                    let sanitized =
                        sanitize_tool_response_value(Some(&Value::String(raw_str.clone())));
                    let obf_req = log_obfuscator::obfuscate(Some(&req_json));
                    let obf_resp = log_obfuscator::obfuscate(Some(&raw_str));
                    let obf_toon = log_obfuscator::obfuscate(Some(&sanitized));

                    self.log_batch.enqueue(NewToolExecutionLog {
                        tenant_id: tenant_id.to_string(),
                        api_tool_id: None,
                        tool_code: Some(request.tool_name.clone()),
                        tool_name: Some(request.tool_name.clone()),
                        session_id: request.session_id,
                        request_payload: obf_req,
                        response_payload: obf_resp,
                        execution_time_ms: elapsed,
                        success: true,
                        error_message: None,
                        system_tool_name: Some(request.tool_name),
                        toon_response_payload: obf_toon,
                        raw_response_size: Some(raw_str.len() as i32),
                        toon_response_size: Some(sanitized.len() as i32),
                        executed_at: Utc::now(),
                    });

                    return Ok(ToolExecuteResponse {
                        success: true,
                        result: Some(Value::String(sanitized)),
                        execution_time_ms: elapsed,
                        tool_type: "system_tool".to_string(),
                        error_message: None,
                    });
                }
                Err(err) => {
                    let elapsed = started.elapsed().as_millis() as i64;
                    let err_msg = err.to_string();
                    self.log_batch.enqueue(NewToolExecutionLog {
                        tenant_id: tenant_id.to_string(),
                        api_tool_id: None,
                        tool_code: Some(request.tool_name.clone()),
                        tool_name: Some(request.tool_name.clone()),
                        session_id: request.session_id,
                        request_payload: log_obfuscator::obfuscate(Some(&req_json)),
                        response_payload: None,
                        execution_time_ms: elapsed,
                        success: false,
                        error_message: Some(err_msg.clone()),
                        system_tool_name: Some(request.tool_name),
                        toon_response_payload: None,
                        raw_response_size: None,
                        toon_response_size: None,
                        executed_at: Utc::now(),
                    });

                    return Ok(ToolExecuteResponse {
                        success: false,
                        result: None,
                        execution_time_ms: elapsed,
                        tool_type: "system_tool".to_string(),
                        error_message: Some(err_msg),
                    });
                }
            }
        }

        // 3. Lookup API Tool
        let cached = match self
            .tool_cache
            .get_cached_tool(tenant_id, &request.tool_name)
            .await?
        {
            Some(ct) => ct,
            None => {
                self.load_tool_by_code_from_db(tenant_id, &request.tool_name)
                    .await?
            }
        };

        if !cached.tool.enabled || !cached.tool.healthy {
            return Err(AppError::ToolExecution(format!(
                "Tool is disabled or unhealthy: {}",
                request.tool_name
            )));
        }

        if !scope_allows_api_tool(
            scope,
            cached.tool.code.as_deref().unwrap_or(&request.tool_name),
            cached.tool.http_method.as_deref(),
        ) {
            return Err(AppError::ToolExecution(format!(
                "Permission denied: this access token does not have permission to execute tool: {}",
                cached.tool.code.as_deref().unwrap_or(&request.tool_name)
            )));
        }

        self.check_oauth2_guard(&cached.provider)?;

        let started = Instant::now();
        let req_json = serde_json::to_string(&scrubbed_params).unwrap_or_else(|_| "{}".to_string());

        match self
            .execute_with_token_refresh(&cached, &scrubbed_params)
            .await
        {
            Ok((result_val, upstream_status, retried)) => {
                let elapsed = started.elapsed().as_millis() as i64;
                let raw_json =
                    serde_json::to_string(&result_val).unwrap_or_else(|_| "null".to_string());
                let sanitized_for_log = sanitize_tool_response_value(Some(&result_val));

                let final_output = if raw {
                    result_val
                } else {
                    Value::String(sanitized_for_log.clone())
                };

                let raw_chars = raw_json.len();
                let toon_chars = sanitized_for_log.len();
                let savings_pct = if raw_chars > 0 && raw_chars > toon_chars {
                    ((raw_chars - toon_chars) as f64 / raw_chars as f64) * 100.0
                } else {
                    0.0
                };

                tracing::info!(
                    tenant_id = %tenant_id,
                    tool_code = ?cached.tool.code,
                    provider_code = ?cached.provider.code,
                    upstream_status = upstream_status,
                    total_ms = elapsed,
                    dynamic_auth_retried = retried,
                    raw_chars = raw_chars,
                    toon_chars = toon_chars,
                    savings_pct = format!("{savings_pct:.1}"),
                    "API tool executed successfully"
                );

                self.log_batch.enqueue(NewToolExecutionLog {
                    tenant_id: tenant_id.to_string(),
                    api_tool_id: Some(cached.tool.id),
                    tool_code: cached.tool.code.clone(),
                    tool_name: cached.tool.name.clone(),
                    session_id: request.session_id,
                    request_payload: log_obfuscator::obfuscate(Some(&req_json)),
                    response_payload: log_obfuscator::obfuscate(Some(&raw_json)),
                    execution_time_ms: elapsed,
                    success: true,
                    error_message: None,
                    system_tool_name: None,
                    toon_response_payload: log_obfuscator::obfuscate(Some(&sanitized_for_log)),
                    raw_response_size: Some(raw_chars as i32),
                    toon_response_size: Some(toon_chars as i32),
                    executed_at: Utc::now(),
                });

                Ok(ToolExecuteResponse {
                    success: true,
                    result: Some(final_output),
                    execution_time_ms: elapsed,
                    tool_type: "api_tool".to_string(),
                    error_message: None,
                })
            }
            Err(err) => {
                let elapsed = started.elapsed().as_millis() as i64;
                let err_msg = err.to_string();
                tracing::warn!(
                    tenant_id = %tenant_id,
                    tool_code = ?cached.tool.code,
                    total_ms = elapsed,
                    error = %err_msg,
                    "API tool execution failed"
                );

                self.log_batch.enqueue(NewToolExecutionLog {
                    tenant_id: tenant_id.to_string(),
                    api_tool_id: Some(cached.tool.id),
                    tool_code: cached.tool.code.clone(),
                    tool_name: cached.tool.name.clone(),
                    session_id: request.session_id,
                    request_payload: log_obfuscator::obfuscate(Some(&req_json)),
                    response_payload: None,
                    execution_time_ms: elapsed,
                    success: false,
                    error_message: Some(err_msg.clone()),
                    system_tool_name: None,
                    toon_response_payload: None,
                    raw_response_size: None,
                    toon_response_size: None,
                    executed_at: Utc::now(),
                });

                Ok(ToolExecuteResponse {
                    success: false,
                    result: None,
                    execution_time_ms: elapsed,
                    tool_type: "api_tool".to_string(),
                    error_message: Some(err_msg),
                })
            }
        }
    }

    pub async fn test_api_tool(
        &self,
        tenant_id: &str,
        tool_id: i64,
        parameters: Map<String, Value>,
    ) -> Result<ToolTestResponse, AppError> {
        self.quota
            .check_and_consume_execution_quota(tenant_id)
            .await?;

        let cached = self.load_tool_by_id_from_db(tenant_id, tool_id).await?;
        let scrubbed_params = match egress_scrubber::scrub_value(Value::Object(parameters)) {
            Value::Object(m) => m,
            _ => Map::new(),
        };

        self.check_oauth2_guard(&cached.provider)?;

        let started = Instant::now();
        let req_json = serde_json::to_string(&scrubbed_params).unwrap_or_else(|_| "{}".to_string());

        match self
            .execute_with_token_refresh(&cached, &scrubbed_params)
            .await
        {
            Ok((result_val, _, _)) => {
                let elapsed = started.elapsed().as_millis() as i64;
                let compact_json =
                    serde_json::to_string(&result_val).unwrap_or_else(|_| "null".to_string());
                let pretty_json = serde_json::to_string_pretty(&result_val)
                    .unwrap_or_else(|_| compact_json.clone());
                let toon_output = sanitize_tool_response_value(Some(&result_val));

                let raw_chars = compact_json.len();
                let toon_chars = toon_output.len();
                let saved_chars = raw_chars.saturating_sub(toon_chars);
                let savings_percentage = if raw_chars > 0 {
                    (saved_chars as f64 / raw_chars as f64) * 100.0
                } else {
                    0.0
                };

                self.log_batch.enqueue(NewToolExecutionLog {
                    tenant_id: tenant_id.to_string(),
                    api_tool_id: Some(cached.tool.id),
                    tool_code: cached.tool.code.clone(),
                    tool_name: cached.tool.name.clone(),
                    session_id: Some("dashboard-tester".to_string()),
                    request_payload: log_obfuscator::obfuscate(Some(&req_json)),
                    response_payload: log_obfuscator::obfuscate(Some(&compact_json)),
                    execution_time_ms: elapsed,
                    success: true,
                    error_message: None,
                    system_tool_name: None,
                    toon_response_payload: log_obfuscator::obfuscate(Some(&toon_output)),
                    raw_response_size: Some(raw_chars as i32),
                    toon_response_size: Some(toon_chars as i32),
                    executed_at: Utc::now(),
                });

                Ok(ToolTestResponse {
                    success: true,
                    tool_id: cached.tool.id,
                    tool_code: cached.tool.code,
                    tool_name: cached.tool.name,
                    raw_result: Some(result_val),
                    compact_json: Some(compact_json),
                    pretty_json: Some(pretty_json),
                    toon_output: Some(toon_output),
                    execution_time_ms: elapsed,
                    raw_chars,
                    toon_chars,
                    saved_chars,
                    savings_percentage,
                    error_message: None,
                })
            }
            Err(err) => {
                let elapsed = started.elapsed().as_millis() as i64;
                let err_msg = err.to_string();

                self.log_batch.enqueue(NewToolExecutionLog {
                    tenant_id: tenant_id.to_string(),
                    api_tool_id: Some(cached.tool.id),
                    tool_code: cached.tool.code.clone(),
                    tool_name: cached.tool.name.clone(),
                    session_id: Some("dashboard-tester".to_string()),
                    request_payload: log_obfuscator::obfuscate(Some(&req_json)),
                    response_payload: None,
                    execution_time_ms: elapsed,
                    success: false,
                    error_message: Some(err_msg.clone()),
                    system_tool_name: None,
                    toon_response_payload: None,
                    raw_response_size: None,
                    toon_response_size: None,
                    executed_at: Utc::now(),
                });

                Ok(ToolTestResponse {
                    success: false,
                    tool_id: cached.tool.id,
                    tool_code: cached.tool.code,
                    tool_name: cached.tool.name,
                    raw_result: None,
                    compact_json: None,
                    pretty_json: None,
                    toon_output: None,
                    execution_time_ms: elapsed,
                    raw_chars: 0,
                    toon_chars: 0,
                    saved_chars: 0,
                    savings_percentage: 0.0,
                    error_message: Some(err_msg),
                })
            }
        }
    }

    fn check_oauth2_guard(&self, provider: &ApiProvider) -> Result<(), AppError> {
        let auth_type = provider
            .authentication_type
            .as_deref()
            .and_then(AuthenticationType::from_db);
        if auth_type == Some(AuthenticationType::Oauth2AuthorizationCode)
            && provider
                .api_key_value
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        {
            return Err(AppError::ToolExecution(format!(
                "OAuth2 authorization is required for {}. Complete login in the Invok UI, then retry this tool.",
                provider.name.as_deref().unwrap_or("this provider")
            )));
        }
        Ok(())
    }

    async fn load_tool_by_code_from_db(
        &self,
        tenant_id: &str,
        code: &str,
    ) -> Result<CachedTool, AppError> {
        let tool = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE code = $1 AND tenant_id = $2",
        )
        .bind(code)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Tool not found: {code}")))?;

        self.hydrate_tool(tenant_id, tool).await
    }

    async fn load_tool_by_id_from_db(
        &self,
        tenant_id: &str,
        id: i64,
    ) -> Result<CachedTool, AppError> {
        let tool = sqlx::query_as::<_, ApiTool>(
            "SELECT * FROM api_tools WHERE id = $1 AND tenant_id = $2",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Tool not found with id: {id}")))?;

        self.hydrate_tool(tenant_id, tool).await
    }

    async fn hydrate_tool(&self, tenant_id: &str, tool: ApiTool) -> Result<CachedTool, AppError> {
        let provider = sqlx::query_as::<_, ApiProvider>(
            "SELECT * FROM api_providers WHERE id = $1 AND tenant_id = $2",
        )
        .bind(tool.provider_id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| {
            AppError::ToolExecution(format!(
                "Provider not found for tool {}",
                tool.code.as_deref().unwrap_or("")
            ))
        })?;

        let parameters = sqlx::query_as::<_, ToolParameter>(
            "SELECT * FROM tool_parameters WHERE api_tool_id = $1 AND tenant_id = $2 ORDER BY id ASC",
        )
        .bind(tool.id)
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        Ok(CachedTool {
            tool,
            provider,
            parameters,
        })
    }

    pub async fn execute_with_token_refresh(
        &self,
        cached: &CachedTool,
        params: &Map<String, Value>,
    ) -> Result<(Value, u16, bool), AppError> {
        let dynamic_token = self.dynamic_tokens.get_token(&cached.provider).await?;
        let can_retry = cached.provider.is_dynamic_auth;
        let keywords = parse_invalidation_keywords(
            cached
                .provider
                .dynamic_auth_invalidation_keywords
                .as_deref(),
        );

        match self
            .execute_api_call(cached, params, dynamic_token.as_deref())
            .await
        {
            Ok((val, status)) => {
                if can_retry && !keywords.is_empty() {
                    let hay = val.to_string().to_ascii_lowercase();
                    if keywords.iter().any(|kw| hay.contains(kw)) {
                        self.dynamic_tokens.invalidate_token(cached.provider.id);
                        let new_tok = self.dynamic_tokens.get_token(&cached.provider).await?;
                        let (retry_val, retry_status) = self
                            .execute_api_call(cached, params, new_tok.as_deref())
                            .await
                            .map_err(|e| AppError::ToolExecution(e.format_error()))?;
                        let retry_hay = retry_val.to_string().to_ascii_lowercase();
                        if keywords.iter().any(|kw| retry_hay.contains(kw)) {
                            return Err(AppError::ToolExecution(
                                "Tool execution failed even after token refresh due to invalidation keywords.".to_string(),
                            ));
                        }
                        return Ok((retry_val, retry_status, true));
                    }
                }
                Ok((val, status, false))
            }
            Err(ExecCallError::HttpStatus { status, body }) => {
                let body_lower = body.to_ascii_lowercase();
                let keyword_hit = can_retry
                    && !keywords.is_empty()
                    && keywords.iter().any(|kw| body_lower.contains(kw));
                if can_retry && (status == 401 || keyword_hit) {
                    self.dynamic_tokens.invalidate_token(cached.provider.id);
                    let new_tok = self.dynamic_tokens.get_token(&cached.provider).await?;
                    match self
                        .execute_api_call(cached, params, new_tok.as_deref())
                        .await
                    {
                        Ok((retry_val, retry_status)) => Ok((retry_val, retry_status, true)),
                        Err(e2) => Err(AppError::ToolExecution(e2.format_error())),
                    }
                } else {
                    Err(AppError::ToolExecution(
                        ExecCallError::HttpStatus { status, body }.format_error(),
                    ))
                }
            }
            Err(ExecCallError::Other(msg)) => {
                let msg_lower = msg.to_ascii_lowercase();
                let keyword_hit = can_retry
                    && !keywords.is_empty()
                    && keywords.iter().any(|kw| msg_lower.contains(kw));
                if keyword_hit {
                    self.dynamic_tokens.invalidate_token(cached.provider.id);
                    let new_tok = self.dynamic_tokens.get_token(&cached.provider).await?;
                    match self
                        .execute_api_call(cached, params, new_tok.as_deref())
                        .await
                    {
                        Ok((retry_val, retry_status)) => Ok((retry_val, retry_status, true)),
                        Err(e2) => Err(AppError::ToolExecution(e2.format_error())),
                    }
                } else {
                    Err(AppError::ToolExecution(msg))
                }
            }
        }
    }

    async fn execute_api_call(
        &self,
        cached: &CachedTool,
        raw_params: &Map<String, Value>,
        dynamic_token: Option<&str>,
    ) -> Result<(Value, u16), ExecCallError> {
        let provider = &cached.provider;
        let tool = &cached.tool;

        let effective_token = dynamic_token.map(ToOwned::to_owned).or_else(|| {
            provider
                .api_key_value
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|v| self.encryption.decrypt(v).unwrap_or_else(|_| v.to_string()))
        });

        let secondary_token = provider
            .secondary_api_key_value
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|v| self.encryption.decrypt(v).unwrap_or_else(|_| v.to_string()));

        // Prepare parameters (unwrap {"value": ...}, apply defaults, inject query auth)
        let mut prepared = prepare_parameters_with_auth(
            raw_params,
            &cached.parameters,
            provider,
            effective_token.as_deref(),
            secondary_token.as_deref(),
        );

        let method = tool
            .http_method
            .as_deref()
            .and_then(HttpMethod::from_db)
            .unwrap_or(HttpMethod::Get);

        let req_method = match method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Post => reqwest::Method::POST,
            HttpMethod::Put => reqwest::Method::PUT,
            HttpMethod::Delete => reqwest::Method::DELETE,
            HttpMethod::Patch => reqwest::Method::PATCH,
            other => {
                return Err(ExecCallError::Other(format!(
                    "Unsupported HTTP method: {}",
                    other.as_str()
                )));
            }
        };

        let endpoint_path = tool.endpoint_path.as_deref().unwrap_or("");
        let (full_url, path_consumed_keys) = build_uri_with_query_params(
            &provider.base_url,
            endpoint_path,
            &mut prepared,
            method,
            provider,
            tool.body_payload_template.as_deref(),
        );

        self.ssrf
            .validate_url(&full_url)
            .await
            .map_err(|e| ExecCallError::Other(e.to_string()))?;

        let mut req_builder = self.http_client.request(req_method.clone(), &full_url);

        // Configure auth headers
        req_builder = apply_auth_headers(
            req_builder,
            provider,
            effective_token.as_deref(),
            secondary_token.as_deref(),
        );

        // Apply custom headers
        if let Some(ref ch_json) = provider.custom_headers_json {
            if let Ok(headers_map) = serde_json::from_str::<HashMap<String, String>>(ch_json) {
                for (k, v) in headers_map {
                    if !v.trim().is_empty() {
                        let val = self.encryption.decrypt(&v).unwrap_or(v);
                        req_builder = req_builder.header(&k, val);
                    }
                }
            }
        }

        // Body handling for POST / PUT / PATCH
        if matches!(
            method,
            HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
        ) {
            if let Some(binary_bytes) = extract_binary_body(
                &prepared,
                &cached.parameters,
                tool.body_payload_template.as_deref(),
            ) {
                req_builder = req_builder
                    .header("content-type", "application/octet-stream")
                    .body(binary_bytes);
            } else {
                let body_params = prepare_body_parameters(
                    &prepared,
                    &path_consumed_keys,
                    &cached.parameters,
                    provider,
                    effective_token.as_deref(),
                    secondary_token.as_deref(),
                );

                if let Some(tpl) = tool
                    .body_payload_template
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    let rendered = interpolate_body_template(tpl, &body_params);
                    req_builder = req_builder
                        .header("content-type", "application/json")
                        .body(rendered);
                } else {
                    req_builder = req_builder
                        .header("content-type", "application/json")
                        .json(&body_params);
                }
            }
        }

        let resp = req_builder
            .send()
            .await
            .map_err(|e| ExecCallError::Other(format!("Upstream request failed: {e}")))?;

        let status = resp.status();
        let body_text = resp
            .text()
            .await
            .map_err(|e| ExecCallError::Other(format!("Failed reading upstream response: {e}")))?;

        if !status.is_success() {
            return Err(ExecCallError::HttpStatus {
                status: status.as_u16(),
                body: body_text,
            });
        }

        let parsed = if body_text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str::<Value>(&body_text).unwrap_or(Value::String(body_text))
        };

        Ok((parsed, status.as_u16()))
    }

    async fn execute_native_tool(
        &self,
        tenant_id: &str,
        tool_name: &str,
        params: &Map<String, Value>,
    ) -> Result<Value, AppError> {
        match tool_name {
            "invok_guide" => {
                let api_name = str_param(params, "api_name");
                let goal = str_param(params, "goal");
                let lang = str_param(params, "lang").unwrap_or("es");
                Ok(crate::services::guide::build_guide(api_name, goal, lang))
            }
            "invok_refresh_tool_cache" => {
                let count = self.tool_cache.refresh_cache(tenant_id).await?;
                Ok(json!({
                    "refreshed": true,
                    "cachedToolsCount": count
                }))
            }
            "invok_import_recipe" => {
                let recipe_json = str_param(params, "recipe_json").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: recipe_json".to_string())
                })?;
                self.import.import_raw(tenant_id, recipe_json).await?;
                Ok(json!({
                    "imported": true,
                    "message": "Import successful"
                }))
            }
            "invok_save_intent" => {
                let agent_id = str_param(params, "agent_id").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: agent_id".to_string())
                })?;
                let intent = str_param(params, "intent").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: intent".to_string())
                })?;
                let confidence = double_param(params, "confidence");
                let res = self
                    .memory
                    .save_intent(
                        tenant_id,
                        agent_id,
                        intent,
                        confidence,
                        str_param(params, "session_id"),
                        str_param(params, "verified"),
                        str_param(params, "boundary_hit"),
                        str_param(params, "tags"),
                    )
                    .await?;
                Ok(serde_json::to_value(res).unwrap_or(Value::Null))
            }
            "invok_get_intent" => {
                let res = self
                    .memory
                    .get_intents(
                        tenant_id,
                        str_param(params, "agent_id"),
                        str_param(params, "tags"),
                    )
                    .await?;
                Ok(serde_json::to_value(res).unwrap_or(Value::Null))
            }
            "invok_complete_intent" => {
                let id = long_param(params, "id")?;
                let res = self.memory.complete_intent(tenant_id, id).await?;
                Ok(serde_json::to_value(res).unwrap_or(Value::Null))
            }
            "invok_delete_intent" => {
                let id = long_param(params, "id")?;
                self.memory.delete_intent(tenant_id, id).await?;
                Ok(json!({ "deleted": true, "id": id }))
            }
            "invok_save_knowledge" => {
                let title = str_param(params, "title").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: title".to_string())
                })?;
                let category = str_param(params, "category").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: category".to_string())
                })?;
                let what = str_param(params, "content_what").ok_or_else(|| {
                    AppError::BadRequest("Missing required parameter: content_what".to_string())
                })?;
                let res = self
                    .memory
                    .save_knowledge(
                        tenant_id,
                        title,
                        category,
                        what,
                        str_param(params, "content_why"),
                        str_param(params, "content_where"),
                        str_param(params, "content_learned"),
                    )
                    .await?;
                Ok(serde_json::to_value(res).unwrap_or(Value::Null))
            }
            "invok_search_knowledge" => {
                let res = self
                    .memory
                    .search_knowledge(
                        tenant_id,
                        str_param(params, "query"),
                        str_param(params, "category"),
                    )
                    .await?;
                Ok(serde_json::to_value(res).unwrap_or(Value::Null))
            }
            "invok_delete_knowledge" => {
                let id = long_param(params, "id")?;
                self.memory.delete_knowledge(tenant_id, id).await?;
                Ok(json!({ "deleted": true, "id": id }))
            }
            other => Err(AppError::NotFound(format!("Unknown system tool: {other}"))),
        }
    }
}

enum ExecCallError {
    HttpStatus { status: u16, body: String },
    Other(String),
}

impl ExecCallError {
    fn format_error(&self) -> String {
        match self {
            Self::HttpStatus { status, body } => {
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    format!("HTTP {status} from upstream API")
                } else {
                    let obf = log_obfuscator::obfuscate(Some(trimmed))
                        .unwrap_or_else(|| trimmed.to_string());
                    format!("HTTP {status} from upstream API | Details: {obf}")
                }
            }
            Self::Other(msg) => msg.clone(),
        }
    }
}

fn str_param<'a>(params: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    params.get(key).and_then(|v| v.as_str())
}

fn long_param(params: &Map<String, Value>, key: &str) -> Result<i64, AppError> {
    match params.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(|| {
                AppError::BadRequest(format!("Missing required numeric parameter: {key}"))
            }),
        Some(Value::String(s)) => s.trim().parse::<i64>().map_err(|_| {
            AppError::BadRequest(format!("Missing required numeric parameter: {key}"))
        }),
        _ => Err(AppError::BadRequest(format!(
            "Missing required numeric parameter: {key}"
        ))),
    }
}

fn double_param(params: &Map<String, Value>, key: &str) -> f64 {
    match params.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn parse_invalidation_keywords(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or("")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn prepare_parameters_with_auth(
    raw_params: &Map<String, Value>,
    tool_params: &[ToolParameter],
    provider: &ApiProvider,
    effective_token: Option<&str>,
    secondary_token: Option<&str>,
) -> Map<String, Value> {
    let mut prepared = Map::new();

    // Unwrap MCP {"value": ...} wrapper objects
    for (k, v) in raw_params {
        if let Value::Object(obj) = v {
            if let Some(inner) = obj.get("value") {
                prepared.insert(k.clone(), inner.clone());
                continue;
            }
        }
        prepared.insert(k.clone(), v.clone());
    }

    // Apply default values
    for p in tool_params {
        let Some(ref pname) = p.name else { continue };
        let Some(ref def) = p.default_value else {
            continue;
        };
        if def.trim().is_empty() {
            continue;
        }
        let missing_or_blank = match prepared.get(pname) {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.is_empty(),
            _ => false,
        };
        if missing_or_blank {
            let parsed_def = parse_default_value(
                def,
                p.param_type.as_deref().and_then(ParameterType::from_db),
            );
            prepared.insert(pname.clone(), parsed_def);
        }
    }

    let auth_type = provider
        .authentication_type
        .as_deref()
        .and_then(AuthenticationType::from_db);
    let key_loc = provider
        .api_key_location
        .as_deref()
        .and_then(ApiKeyLocation::from_db);

    if auth_type == Some(AuthenticationType::ApiKey)
        && key_loc == Some(ApiKeyLocation::QueryParameter)
    {
        if let (Some(kname), Some(tok)) = (provider.api_key_name.as_deref(), effective_token) {
            prepared.insert(kname.to_string(), Value::String(tok.to_string()));
        }
    }

    let sec_loc = provider
        .secondary_api_key_location
        .as_deref()
        .and_then(ApiKeyLocation::from_db);
    if sec_loc == Some(ApiKeyLocation::QueryParameter) {
        if let (Some(sname), Some(stok)) =
            (provider.secondary_api_key_name.as_deref(), secondary_token)
        {
            prepared.insert(sname.to_string(), Value::String(stok.to_string()));
        }
    }

    prepared
}

fn parse_default_value(raw: &str, ptype: Option<ParameterType>) -> Value {
    match ptype {
        Some(ParameterType::Number) => {
            if !raw.contains('.') {
                if let Ok(i) = raw.trim().parse::<i64>() {
                    return Value::Number(i.into());
                }
            }
            if let Ok(f) = raw.trim().parse::<f64>() {
                if let Some(n) = serde_json::Number::from_f64(f) {
                    return Value::Number(n);
                }
            }
            Value::String(raw.to_string())
        }
        Some(ParameterType::Boolean) => match raw.trim().to_ascii_lowercase().as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::String(raw.to_string()),
        },
        _ => Value::String(raw.to_string()),
    }
}

fn build_uri_with_query_params(
    base_url: &str,
    endpoint_path: &str,
    prepared: &mut Map<String, Value>,
    method: HttpMethod,
    provider: &ApiProvider,
    body_template: Option<&str>,
) -> (String, HashSet<String>) {
    let mut consumed_path_keys = HashSet::new();
    let mut uri_path = endpoint_path.to_string();

    for cap in PATH_PARAM_RE.captures_iter(endpoint_path) {
        let placeholder = &cap[0];
        let key = &cap[1];
        if let Some(val) = prepared.get(key) {
            if !val.is_null() {
                let s = value_to_param_string(val);
                uri_path = uri_path.replace(placeholder, &s);
                consumed_path_keys.insert(key.to_string());
            }
        }
    }

    for k in &consumed_path_keys {
        prepared.remove(k);
    }

    // Determine query parameters
    let mut query_pairs: Vec<(String, String)> = Vec::new();
    if matches!(method, HttpMethod::Get | HttpMethod::Delete) {
        for (k, v) in prepared.iter() {
            if !v.is_null() {
                let s = value_to_param_string(v);
                if !s.is_empty() {
                    query_pairs.push((k.clone(), s));
                }
            }
        }
    } else if matches!(
        method,
        HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
    ) {
        let auth_type = provider
            .authentication_type
            .as_deref()
            .and_then(AuthenticationType::from_db);
        let key_loc = provider
            .api_key_location
            .as_deref()
            .and_then(ApiKeyLocation::from_db);
        let sec_loc = provider
            .secondary_api_key_location
            .as_deref()
            .and_then(ApiKeyLocation::from_db);

        let mut primary_query_key = None;
        if auth_type == Some(AuthenticationType::ApiKey)
            && key_loc == Some(ApiKeyLocation::QueryParameter)
        {
            if let Some(ref kname) = provider.api_key_name {
                if let Some(v) = prepared.get(kname) {
                    if !v.is_null() {
                        query_pairs.push((kname.clone(), value_to_param_string(v)));
                        primary_query_key = Some(kname.as_str());
                    }
                }
            }
        }

        let mut secondary_query_key = None;
        if sec_loc == Some(ApiKeyLocation::QueryParameter) {
            if let Some(ref sname) = provider.secondary_api_key_name {
                if let Some(v) = prepared.get(sname) {
                    if !v.is_null() {
                        query_pairs.push((sname.clone(), value_to_param_string(v)));
                        secondary_query_key = Some(sname.as_str());
                    }
                }
            }
        }

        if let Some(tpl) = body_template.filter(|s| !s.trim().is_empty()) {
            let primary_in_body = if auth_type == Some(AuthenticationType::ApiKey)
                && key_loc == Some(ApiKeyLocation::InBody)
            {
                provider.api_key_name.as_deref()
            } else {
                None
            };
            let sec_in_body = if sec_loc == Some(ApiKeyLocation::InBody) {
                provider.secondary_api_key_name.as_deref()
            } else {
                None
            };

            for (k, v) in prepared.iter() {
                if v.is_null()
                    || Some(k.as_str()) == primary_query_key
                    || Some(k.as_str()) == secondary_query_key
                    || Some(k.as_str()) == primary_in_body
                    || Some(k.as_str()) == sec_in_body
                {
                    continue;
                }
                let s = value_to_param_string(v);
                if s.is_empty() {
                    continue;
                }
                let token_marker = format!("{{{{{k}}}}}");
                if !tpl.contains(&token_marker) {
                    query_pairs.push((k.clone(), s));
                }
            }
        }
    }

    let clean_base = base_url.trim_end_matches('/');
    let clean_path = uri_path.trim_start_matches('/');
    let mut full = if clean_path.is_empty() {
        clean_base.to_string()
    } else {
        format!("{clean_base}/{clean_path}")
    };

    if !query_pairs.is_empty() {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in query_pairs {
            ser.append_pair(&k, &v);
        }
        let qs = ser.finish();
        if full.contains('?') {
            full.push('&');
        } else {
            full.push('?');
        }
        full.push_str(&qs);
    }

    (full, consumed_path_keys)
}

fn apply_auth_headers(
    mut builder: reqwest::RequestBuilder,
    provider: &ApiProvider,
    effective_token: Option<&str>,
    secondary_token: Option<&str>,
) -> reqwest::RequestBuilder {
    let auth_type = provider
        .authentication_type
        .as_deref()
        .and_then(AuthenticationType::from_db);
    let key_loc = provider
        .api_key_location
        .as_deref()
        .and_then(ApiKeyLocation::from_db);

    if let (Some(at), Some(tok)) = (auth_type, effective_token) {
        match at {
            AuthenticationType::ApiKey => {
                if key_loc == Some(ApiKeyLocation::Header) {
                    let hname = provider
                        .api_key_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("X-API-Key");
                    builder = builder.header(hname, tok);
                }
            }
            AuthenticationType::BearerToken | AuthenticationType::Oauth2AuthorizationCode => {
                builder = builder.bearer_auth(tok);
            }
            AuthenticationType::BasicAuth => {
                builder = builder.header("Authorization", format!("Basic {tok}"));
            }
            AuthenticationType::None => {}
        }

        let sec_loc = provider
            .secondary_api_key_location
            .as_deref()
            .and_then(ApiKeyLocation::from_db);
        if sec_loc == Some(ApiKeyLocation::Header) {
            if let (Some(sname), Some(stok)) =
                (provider.secondary_api_key_name.as_deref(), secondary_token)
            {
                builder = builder.header(sname, stok);
            }
        }
    }

    builder
}

fn extract_binary_body(
    prepared: &Map<String, Value>,
    tool_params: &[ToolParameter],
    body_template: Option<&str>,
) -> Option<Vec<u8>> {
    if body_template.is_some_and(|s| !s.trim().is_empty()) {
        return None;
    }
    let file_params: Vec<&ToolParameter> = tool_params
        .iter()
        .filter(|p| {
            p.param_type.as_deref().and_then(ParameterType::from_db) == Some(ParameterType::File)
        })
        .collect();
    if file_params.len() != 1 {
        return None;
    }
    let pname = file_params[0].name.as_deref()?;
    let val = prepared.get(pname)?;
    let raw_str = val.as_str()?;

    let payload = if raw_str.starts_with("data:") {
        if let Some((_, b64)) = raw_str.split_once(',') {
            b64
        } else {
            raw_str
        }
    } else {
        raw_str
    };

    if let Ok(bytes) = STANDARD.decode(payload.trim()) {
        Some(bytes)
    } else {
        Some(raw_str.as_bytes().to_vec())
    }
}

fn prepare_body_parameters(
    prepared: &Map<String, Value>,
    path_consumed_keys: &HashSet<String>,
    tool_params: &[ToolParameter],
    provider: &ApiProvider,
    effective_token: Option<&str>,
    secondary_token: Option<&str>,
) -> Map<String, Value> {
    let mut body = Map::new();

    let auth_type = provider
        .authentication_type
        .as_deref()
        .and_then(AuthenticationType::from_db);
    let key_loc = provider
        .api_key_location
        .as_deref()
        .and_then(ApiKeyLocation::from_db);
    let sec_loc = provider
        .secondary_api_key_location
        .as_deref()
        .and_then(ApiKeyLocation::from_db);

    let primary_query_key = if auth_type == Some(AuthenticationType::ApiKey)
        && key_loc == Some(ApiKeyLocation::QueryParameter)
    {
        provider.api_key_name.as_deref()
    } else {
        None
    };

    let secondary_query_key = if sec_loc == Some(ApiKeyLocation::QueryParameter) {
        provider.secondary_api_key_name.as_deref()
    } else {
        None
    };

    let array_param_names: HashSet<&str> = tool_params
        .iter()
        .filter(|p| {
            p.param_type.as_deref().and_then(ParameterType::from_db) == Some(ParameterType::Array)
        })
        .filter_map(|p| p.name.as_deref())
        .collect();

    for (k, v) in prepared {
        if path_consumed_keys.contains(k)
            || Some(k.as_str()) == primary_query_key
            || Some(k.as_str()) == secondary_query_key
        {
            continue;
        }
        let mut val = v.clone();
        if array_param_names.contains(k.as_str()) {
            if let Value::String(ref s) = val {
                let trimmed = s.trim();
                if trimmed.starts_with('[') {
                    if let Ok(arr @ Value::Array(_)) = serde_json::from_str::<Value>(trimmed) {
                        val = arr;
                    }
                }
            }
        }
        body.insert(k.clone(), val);
    }

    if auth_type == Some(AuthenticationType::ApiKey) && key_loc == Some(ApiKeyLocation::InBody) {
        if let (Some(kname), Some(tok)) = (provider.api_key_name.as_deref(), effective_token) {
            body.insert(kname.to_string(), Value::String(tok.to_string()));
        }
    }

    if sec_loc == Some(ApiKeyLocation::InBody) {
        if let (Some(sname), Some(stok)) =
            (provider.secondary_api_key_name.as_deref(), secondary_token)
        {
            body.insert(sname.to_string(), Value::String(stok.to_string()));
        }
    }

    body
}

fn value_to_param_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn make_service(ssrf_private: bool) -> (ToolExecutionService, EncryptionService) {
        let enc = EncryptionService::new("test-key-1234567890", true).unwrap();
        let db = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost:5432/invok")
            .unwrap();
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let ssrf = Arc::new(SsrfValidator::new(ssrf_private, &[]));
        let config = Arc::new(crate::config::AppConfig::from_env());
        let quota = QuotaService::new(db.clone(), config);
        let cache = ToolCacheManager::new(db.clone());
        let dyn_mgr = DynamicTokenManager::new(http.clone(), enc.clone(), Arc::clone(&ssrf));
        let (log_batch, _) = LogBatchProcessor::spawn(db.clone());
        let memory = MemoryService::new(db.clone());
        let import = ImportService::new(db.clone(), enc.clone(), quota.clone(), cache.clone());
        let svc = ToolExecutionService::new(
            db,
            http,
            enc.clone(),
            ssrf,
            quota,
            cache,
            dyn_mgr,
            log_batch,
            memory,
            import,
        );
        (svc, enc)
    }

    fn base_cached(uri: &str) -> CachedTool {
        CachedTool {
            tool: ApiTool {
                id: 1,
                tenant_id: "t1".to_string(),
                code: Some("test_tool".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("Test Tool".to_string()),
                description: None,
                provider_id: 10,
                endpoint_path: Some("/items/{itemId}".to_string()),
                http_method: Some("POST".to_string()),
                last_health_check: None,
                healthy: true,
                body_payload_template: Some(r#"{"name":"{{name}}","tags":{{tags}}}"#.to_string()),
                is_exportable: false,
            },
            provider: ApiProvider {
                id: 10,
                tenant_id: "t1".to_string(),
                code: Some("prov".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("Prov".to_string()),
                base_url: uri.to_string(),
                authentication_type: Some("BEARER_TOKEN".to_string()),
                api_key_location: Some("HEADER".to_string()),
                api_key_name: None,
                custom_headers_json: None,
                api_key_value: None,
                is_oauth2: false,
                oauth2_client_id: None,
                oauth2_client_secret: None,
                oauth2_authorization_url: None,
                oauth2_token_url: None,
                oauth2_scopes: None,
                oauth2_redirect_uri: None,
                oauth2_refresh_token: None,
                oauth2_access_token_expires_at: None,
                oauth_preset_id: None,
                oauth_connection_config_json: None,
                is_dynamic_auth: false,
                dynamic_auth_url: None,
                dynamic_auth_method: None,
                dynamic_auth_payload: None,
                dynamic_auth_payload_type: None,
                dynamic_auth_payload_location: None,
                dynamic_auth_token_extraction_path: None,
                dynamic_auth_invalidation_keywords: None,
                is_exportable: false,
                secondary_api_key_name: None,
                secondary_api_key_value: None,
                secondary_api_key_location: None,
            },
            parameters: vec![ToolParameter {
                id: 1,
                tenant_id: "t1".to_string(),
                code: Some("p1".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("tags".to_string()),
                param_type: Some("ARRAY".to_string()),
                description: None,
                required: Some(false),
                default_value: None,
                api_tool_id: Some(1),
            }],
        }
    }

    #[tokio::test]
    async fn executes_post_with_path_query_template_and_dynamic_retry_on_401() {
        let server = MockServer::start().await;
        let (svc, _) = make_service(true);
        let mut cached = base_cached(&server.uri());
        cached.provider.is_dynamic_auth = true;
        cached.provider.dynamic_auth_url = Some(format!("{}/login", server.uri()));
        cached.provider.dynamic_auth_method = Some("POST".to_string());
        cached.provider.dynamic_auth_token_extraction_path = Some("token".to_string());

        // First login -> stale_tok
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "stale_tok"})))
            .up_to_n_times(1)
            .mount(&server)
            .await;

        // Second login -> fresh_tok
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "fresh_tok"})))
            .mount(&server)
            .await;

        // First call with stale_tok -> 401
        Mock::given(method("POST"))
            .and(path("/items/99"))
            .and(header("authorization", "Bearer stale_tok"))
            .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized"))
            .mount(&server)
            .await;

        // Retry with fresh_tok -> 200
        Mock::given(method("POST"))
            .and(path("/items/99"))
            .and(query_param("filter", "active"))
            .and(header("authorization", "Bearer fresh_tok"))
            .and(body_json(json!({"name": "Widget", "tags": ["a", "b"]})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true})))
            .mount(&server)
            .await;

        let mut params = Map::new();
        params.insert("itemId".to_string(), json!({"value": "99"}));
        params.insert("name".to_string(), json!("Widget"));
        params.insert("tags".to_string(), json!("[\"a\", \"b\"]"));
        params.insert("filter".to_string(), json!("active"));

        let (val, status, retried) = svc
            .execute_with_token_refresh(&cached, &params)
            .await
            .unwrap();
        assert_eq!(status, 200);
        assert!(retried);
        assert_eq!(val["ok"], true);
    }

    #[tokio::test]
    async fn executes_binary_file_upload() {
        let server = MockServer::start().await;
        let (svc, enc) = make_service(true);
        let mut cached = base_cached(&server.uri());
        cached.tool.endpoint_path = Some("/upload".to_string());
        cached.tool.body_payload_template = None;
        cached.provider.api_key_value = Some(enc.encrypt("api-secret").unwrap());
        cached.parameters = vec![ToolParameter {
            id: 2,
            tenant_id: "t1".to_string(),
            code: Some("f".to_string()),
            enabled: true,
            created_at: None,
            updated_at: None,
            name: Some("file".to_string()),
            param_type: Some("FILE".to_string()),
            description: None,
            required: Some(true),
            default_value: None,
            api_tool_id: Some(1),
        }];

        Mock::given(method("POST"))
            .and(path("/upload"))
            .and(header("content-type", "application/octet-stream"))
            .and(header("authorization", "Bearer api-secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"uploaded": 5})))
            .mount(&server)
            .await;

        let mut params = Map::new();
        params.insert("file".to_string(), json!("data:text/plain;base64,aGVsbG8="));

        let (val, status, retried) = svc
            .execute_with_token_refresh(&cached, &params)
            .await
            .unwrap();
        assert_eq!(status, 200);
        assert!(!retried);
        assert_eq!(val["uploaded"], 5);
    }
}
