use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

use crate::config::AppConfig;
use crate::error::AppError;
use crate::middleware::context::TokenScope;
use crate::services::discovery::ToolDiscoveryService;
use crate::services::execution::{ToolExecuteRequest, ToolExecutionService};

pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
pub const DEFAULT_NEGOTIATED_PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, Clone, Serialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpContent {
    #[serde(rename = "type")]
    pub content_type: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpToolCallResponse {
    pub content: Vec<McpContent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpToolsListResponse {
    pub tools: Vec<McpTool>,
}

pub enum RpcDispatchOutcome {
    AcceptedNotification,
    JsonRpcEnvelope(Value),
}

#[derive(Clone)]
pub struct McpRpcHandlerService {
    config: Arc<AppConfig>,
    discovery: ToolDiscoveryService,
    execution: ToolExecutionService,
}

impl McpRpcHandlerService {
    pub fn new(
        config: Arc<AppConfig>,
        discovery: ToolDiscoveryService,
        execution: ToolExecutionService,
    ) -> Self {
        Self {
            config,
            discovery,
            execution,
        }
    }

    pub async fn dispatch(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
        root: &Value,
    ) -> RpcDispatchOutcome {
        let Some(obj) = root.as_object() else {
            return RpcDispatchOutcome::JsonRpcEnvelope(error_envelope(
                Value::Null,
                -32700,
                "Parse error",
            ));
        };

        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        let jsonrpc = obj.get("jsonrpc").and_then(|v| v.as_str()).unwrap_or("");
        if jsonrpc != "2.0" {
            return RpcDispatchOutcome::JsonRpcEnvelope(error_envelope(
                id,
                -32600,
                "Invalid Request",
            ));
        }

        let method = obj
            .get("method")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if method.is_empty() {
            return RpcDispatchOutcome::JsonRpcEnvelope(error_envelope(
                id,
                -32600,
                "Invalid Request",
            ));
        }

        if is_notification(obj) {
            return RpcDispatchOutcome::AcceptedNotification;
        }

        let params = obj.get("params");

        let envelope = match method {
            "initialize" => self.handle_initialize(&id, params),
            "ping" => success_envelope(id, json!({})),
            "tools/list" => self.handle_tools_list(&id, tenant_id, scope).await,
            "tools/call" => self.handle_tools_call(&id, tenant_id, scope, params).await,
            _ => error_envelope(id, -32601, &format!("Method not found: {method}")),
        };

        RpcDispatchOutcome::JsonRpcEnvelope(envelope)
    }

    pub async fn list_tools_payload(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
    ) -> McpToolsListResponse {
        let resp = self.discovery.discover_tools(tenant_id, scope).await;
        let tools = resp
            .tools
            .into_iter()
            .map(|td| McpTool {
                name: td.name,
                description: td.description,
                input_schema: td.parameters,
            })
            .collect();
        McpToolsListResponse { tools }
    }

    pub async fn call_tool_direct(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
        name: &str,
        arguments: Map<String, Value>,
    ) -> Result<McpToolCallResponse, AppError> {
        let resp = self
            .execution
            .execute_api_tool(
                tenant_id,
                scope,
                ToolExecuteRequest {
                    tool_name: name.to_string(),
                    parameters: Some(arguments),
                    session_id: None,
                },
                false,
            )
            .await?;

        let text = if resp.success {
            match resp.result {
                Some(Value::String(s)) => s,
                Some(other) => other.to_string(),
                None => String::new(),
            }
        } else {
            resp.error_message
                .unwrap_or_else(|| "Error ejecutando herramienta".to_string())
        };

        Ok(McpToolCallResponse {
            content: vec![McpContent {
                content_type: "text".to_string(),
                text,
            }],
        })
    }

    fn handle_initialize(&self, id: &Value, params: Option<&Value>) -> Value {
        let requested = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");

        let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            requested
        } else {
            DEFAULT_NEGOTIATED_PROTOCOL_VERSION
        };

        success_envelope(
            id.clone(),
            json!({
                "protocolVersion": negotiated,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": self.config.mcp_server_name,
                    "version": self.config.mcp_version
                }
            }),
        )
    }

    async fn handle_tools_list(
        &self,
        id: &Value,
        tenant_id: &str,
        scope: Option<&TokenScope>,
    ) -> Value {
        let payload = self.list_tools_payload(tenant_id, scope).await;
        success_envelope(
            id.clone(),
            serde_json::to_value(payload).unwrap_or(json!({"tools": []})),
        )
    }

    async fn handle_tools_call(
        &self,
        id: &Value,
        tenant_id: &str,
        scope: Option<&TokenScope>,
        params: Option<&Value>,
    ) -> Value {
        let Some(pobj) = params.and_then(|v| v.as_object()) else {
            return error_envelope(id.clone(), -32602, "Invalid params: missing params object");
        };

        let Some(name) = pobj
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return error_envelope(id.clone(), -32602, "Invalid params: missing tool name");
        };

        let arguments = match pobj.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => {
                return error_envelope(
                    id.clone(),
                    -32602,
                    "Invalid params: arguments must be a JSON object",
                );
            }
        };

        match self
            .call_tool_direct(tenant_id, scope, name, arguments)
            .await
        {
            Ok(result) => success_envelope(
                id.clone(),
                serde_json::to_value(result).unwrap_or(json!({"content": []})),
            ),
            Err(AppError::QuotaExceeded(msg)) => error_envelope(id.clone(), -32029, &msg),
            Err(AppError::BadRequest(msg)) => {
                error_envelope(id.clone(), -32602, &format!("Invalid params: {msg}"))
            }
            Err(err) => error_envelope(id.clone(), -32603, &format!("Internal error: {err}")),
        }
    }
}

fn is_notification(obj: &Map<String, Value>) -> bool {
    match obj.get("id") {
        None | Some(Value::Null) => true,
        Some(_) => false,
    }
}

pub fn success_envelope(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

pub fn error_envelope(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::crypto::EncryptionService;
    use crate::db::models::{ApiProvider, ApiTool, ToolParameter};
    use crate::services::dynamic_token::DynamicTokenManager;
    use crate::services::log_batch::LogBatchProcessor;
    use crate::services::memory::MemoryService;
    use crate::services::quota::QuotaService;
    use crate::services::tool_cache::{CachedTool, ToolCacheManager};
    use crate::util::ssrf::SsrfValidator;
    use std::collections::HashSet;

    fn make_mcp_handler_with_memory(
        memory_tools_enabled: bool,
    ) -> (McpRpcHandlerService, ToolCacheManager) {
        let mut cfg = AppConfig::from_env();
        cfg.memory_tools_enabled = memory_tools_enabled;
        let config = Arc::new(cfg);
        let db = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost:5432/invok")
            .unwrap();
        let enc = EncryptionService::new("test-key-1234567890", true).unwrap();
        let ssrf = Arc::new(SsrfValidator::new(true, &[]));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let cache = ToolCacheManager::new(db.clone());
        let quota = QuotaService::new(db.clone(), Arc::clone(&config));
        let dyn_mgr = DynamicTokenManager::new(http.clone(), enc.clone(), Arc::clone(&ssrf));
        let (log_batch, _) = LogBatchProcessor::spawn(db.clone());
        let memory = MemoryService::new(db.clone());
        let import = crate::services::import::ImportService::new(
            db.clone(),
            enc.clone(),
            quota.clone(),
            cache.clone(),
        );
        let exec = ToolExecutionService::new(
            db.clone(),
            http,
            enc,
            ssrf,
            quota,
            cache.clone(),
            dyn_mgr,
            log_batch,
            memory,
            import,
        );
        let disc = ToolDiscoveryService::new(Arc::clone(&config), db, cache.clone());
        (McpRpcHandlerService::new(config, disc, exec), cache)
    }

    fn sample_tool(code: &str, method: &str) -> CachedTool {
        CachedTool {
            tool: ApiTool {
                id: 1,
                tenant_id: "t1".to_string(),
                code: Some(code.to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some(code.to_string()),
                description: Some("desc".to_string()),
                provider_id: 1,
                endpoint_path: Some("/x".to_string()),
                http_method: Some(method.to_string()),
                last_health_check: None,
                healthy: true,
                body_payload_template: None,
                is_exportable: false,
            },
            provider: ApiProvider {
                id: 1,
                tenant_id: "t1".to_string(),
                code: Some("p".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("P".to_string()),
                base_url: "https://example.com".to_string(),
                authentication_type: None,
                api_key_location: None,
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
                code: Some("a".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("items".to_string()),
                param_type: Some("ARRAY".to_string()),
                description: Some("arr".to_string()),
                required: Some(true),
                default_value: None,
                api_tool_id: Some(1),
            }],
        }
    }

    #[tokio::test]
    async fn handles_initialize_ping_notifications_and_errors() {
        let (handler, _) = make_mcp_handler_with_memory(false);

        // initialize negotiates known version
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" }
        });
        let RpcDispatchOutcome::JsonRpcEnvelope(env) =
            handler.dispatch("t1", None, &init_req).await
        else {
            panic!("expected envelope");
        };
        assert_eq!(env["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(env["result"]["serverInfo"]["name"], "Invok");

        // unknown version falls back to 2025-03-26
        let init_fallback = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "initialize",
            "params": { "protocolVersion": "1999-01-01" }
        });
        let RpcDispatchOutcome::JsonRpcEnvelope(env2) =
            handler.dispatch("t1", None, &init_fallback).await
        else {
            panic!("expected envelope");
        };
        assert_eq!(env2["result"]["protocolVersion"], "2025-03-26");

        // ping
        let RpcDispatchOutcome::JsonRpcEnvelope(ping_env) = handler
            .dispatch(
                "t1",
                None,
                &json!({"jsonrpc":"2.0","id":"p1","method":"ping"}),
            )
            .await
        else {
            panic!("expected envelope");
        };
        assert_eq!(ping_env["result"], json!({}));

        // notification -> AcceptedNotification
        assert!(matches!(
            handler
                .dispatch(
                    "t1",
                    None,
                    &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
                )
                .await,
            RpcDispatchOutcome::AcceptedNotification
        ));

        // unknown method -> -32601
        let RpcDispatchOutcome::JsonRpcEnvelope(err_env) = handler
            .dispatch(
                "t1",
                None,
                &json!({"jsonrpc":"2.0","id":3,"method":"foo/bar"}),
            )
            .await
        else {
            panic!("expected envelope");
        };
        assert_eq!(err_env["error"]["code"], -32601);

        // invalid jsonrpc -> -32600
        let RpcDispatchOutcome::JsonRpcEnvelope(bad_env) = handler
            .dispatch("t1", None, &json!({"jsonrpc":"1.0","id":4,"method":"ping"}))
            .await
        else {
            panic!("expected envelope");
        };
        assert_eq!(bad_env["error"]["code"], -32600);
    }

    #[tokio::test]
    async fn tools_list_respects_token_scope_and_array_items_schema() {
        let (handler, cache) = make_mcp_handler_with_memory(false);
        cache.insert_for_test("t1", sample_tool("read_tool", "GET"));
        cache.insert_for_test("t1", sample_tool("write_tool", "POST"));

        let ro_scope = TokenScope {
            token_id: 1,
            token_name: "RO".to_string(),
            admin: false,
            read_only: true,
            allowed_tool_codes: HashSet::new(),
        };

        let RpcDispatchOutcome::JsonRpcEnvelope(env) = handler
            .dispatch(
                "t1",
                Some(&ro_scope),
                &json!({"jsonrpc":"2.0","id":10,"method":"tools/list"}),
            )
            .await
        else {
            panic!("expected envelope");
        };
        let tools = env["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "read_tool");
        assert_eq!(
            tools[0]["inputSchema"]["properties"]["items"]["items"]["type"],
            "string"
        );

        // Admin scope includes built-in system + memory tools
        let admin_scope = TokenScope {
            token_id: 2,
            token_name: "Admin".to_string(),
            admin: true,
            read_only: false,
            allowed_tool_codes: HashSet::new(),
        };
        let RpcDispatchOutcome::JsonRpcEnvelope(admin_env) = handler
            .dispatch(
                "t1",
                Some(&admin_scope),
                &json!({"jsonrpc":"2.0","id":11,"method":"tools/list"}),
            )
            .await
        else {
            panic!("expected envelope");
        };
        let admin_tools = admin_env["result"]["tools"].as_array().unwrap();
        assert_eq!(admin_tools.len(), 4); // 2 API tools + 2 default core tools (invok_import_recipe + memory tools disabled by default)
        assert!(!admin_tools
            .iter()
            .any(|t| t["name"] == "invok_import_recipe"));

        // With memory_tools_enabled = true, 7 memory tools (intent + knowledge) are also included
        let (handler_mem, cache_mem) = make_mcp_handler_with_memory(true);
        cache_mem.insert_for_test("t1", sample_tool("read_tool", "GET"));
        cache_mem.insert_for_test("t1", sample_tool("write_tool", "POST"));
        let RpcDispatchOutcome::JsonRpcEnvelope(mem_env) = handler_mem
            .dispatch(
                "t1",
                Some(&admin_scope),
                &json!({"jsonrpc":"2.0","id":12,"method":"tools/list"}),
            )
            .await
        else {
            panic!("expected envelope");
        };
        let mem_tools = mem_env["result"]["tools"].as_array().unwrap();
        assert_eq!(mem_tools.len(), 11); // 2 API tools + 2 core + 7 memory
    }
}
