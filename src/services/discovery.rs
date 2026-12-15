use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use std::sync::Arc;

use crate::config::AppConfig;
use crate::db::models::ParameterType;
use crate::middleware::context::{scope_allows_api_tool, scope_allows_system_tool, TokenScope};
use crate::services::tool_cache::{CachedTool, ToolCacheManager};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub tool_type: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDiscoveryResponse {
    pub tools: Vec<ToolDefinition>,
    pub total_count: usize,
    pub last_updated: DateTime<Utc>,
}

#[derive(Clone)]
pub struct ToolDiscoveryService {
    config: Arc<AppConfig>,
    db: PgPool,
    tool_cache: ToolCacheManager,
}

impl ToolDiscoveryService {
    pub fn new(config: Arc<AppConfig>, db: PgPool, tool_cache: ToolCacheManager) -> Self {
        Self {
            config,
            db,
            tool_cache,
        }
    }

    async fn is_llm_import_allowed(&self, tenant_id: &str) -> bool {
        match sqlx::query_scalar::<_, bool>(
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
                    "Failed checking allow_llm_import; failing closed"
                );
                false
            }
        }
    }

    pub async fn discover_tools(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
    ) -> ToolDiscoveryResponse {
        let mut defs = Vec::new();

        match self.tool_cache.get_all_cached_tools(tenant_id).await {
            Ok(cached_tools) => {
                for ct in cached_tools {
                    let Some(ref code) = ct.tool.code else {
                        continue;
                    };
                    if scope_allows_api_tool(scope, code, ct.tool.http_method.as_deref()) {
                        defs.push(tool_definition_from_cached(&ct));
                    }
                }
            }
            Err(e) => {
                tracing::error!(tenant_id = %tenant_id, error = %e, "Error discovering cached API tools");
                return ToolDiscoveryResponse {
                    tools: Vec::new(),
                    total_count: 0,
                    last_updated: Utc::now(),
                };
            }
        }

        if scope_allows_system_tool(scope, "invok_system") {
            let allow_llm_import = self.is_llm_import_allowed(tenant_id).await;
            defs.extend(core_system_tools(allow_llm_import));
            if self.config.memory_tools_enabled {
                defs.extend(native_memory_tools());
            }
        }

        let total_count = defs.len();
        ToolDiscoveryResponse {
            tools: defs,
            total_count,
            last_updated: Utc::now(),
        }
    }
}

pub fn tool_definition_from_cached(ct: &CachedTool) -> ToolDefinition {
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();

    for p in &ct.parameters {
        let Some(ref pname) = p.name else {
            continue;
        };
        let ptype = p
            .param_type
            .as_deref()
            .and_then(ParameterType::from_db)
            .unwrap_or(ParameterType::String);

        let mut prop = Map::new();
        prop.insert(
            "type".to_string(),
            Value::String(ptype.json_schema_type().to_string()),
        );
        if ptype == ParameterType::Array {
            prop.insert("items".to_string(), json!({ "type": "string" }));
        }
        if let Some(ref desc) = p.description {
            prop.insert("description".to_string(), Value::String(desc.clone()));
        }
        if let Some(ref def) = p.default_value {
            if !def.trim().is_empty() {
                prop.insert("default".to_string(), Value::String(def.clone()));
            }
        }
        properties.insert(pname.clone(), Value::Object(prop));

        if p.required == Some(true) {
            required.push(Value::String(pname.clone()));
        }
    }

    ToolDefinition {
        name: ct.tool.code.clone().unwrap_or_default(),
        description: ct.tool.description.clone().unwrap_or_default(),
        tool_type: "api_tool".to_string(),
        parameters: json!({
            "type": "object",
            "properties": properties,
            "required": required
        }),
    }
}

fn core_system_tools(allow_llm_import: bool) -> Vec<ToolDefinition> {
    let mut tools = vec![
        ToolDefinition {
            name: "invok_guide".to_string(),
            description:
                "Returns concise Invok setup and recipe guidance for configuring external APIs."
                    .to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "api_name": { "type": "string", "description": "Name of the API being configured" },
                    "goal": { "type": "string", "description": "Intended automation goal" },
                    "lang": { "type": "string", "description": "Language code (es or en)" }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "invok_refresh_tool_cache".to_string(),
            description: "Refreshes the in-memory tool cache for the current tenant.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
        },
    ];

    if allow_llm_import {
        tools.push(ToolDefinition {
            name: "invok_import_recipe".to_string(),
            description: "Imports an Invok JSON recipe or OpenAPI/Swagger specification into the current tenant.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "recipe_json": { "type": "string", "description": "Invok JSON array or OpenAPI JSON/YAML string" }
                },
                "required": ["recipe_json"]
            }),
        });
    }

    tools
}

fn native_memory_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "invok_save_intent".to_string(),
            description: "Saves an agent intent checkpoint with confidence and optional verification notes.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" },
                    "intent": { "type": "string" },
                    "confidence": { "type": "number" },
                    "session_id": { "type": "string" },
                    "verified": { "type": "string" },
                    "boundary_hit": { "type": "string" },
                    "tags": { "type": "string" }
                },
                "required": ["agent_id", "intent", "confidence"]
            }),
        },
        ToolDefinition {
            name: "invok_get_intent".to_string(),
            description: "Retrieves active (incomplete) intent memories, optionally filtered by agent_id or tags.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" },
                    "tags": { "type": "string" }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "invok_complete_intent".to_string(),
            description: "Marks an intent memory as completed by ID.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "number" } },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "invok_delete_intent".to_string(),
            description: "Deletes an intent memory by ID.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "number" } },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "invok_save_knowledge".to_string(),
            description: "Persists structured engineering/domain knowledge under a category.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "category": { "type": "string", "description": "ARCHITECTURE|BUGFIX|DECISION|PATTERN|LEARNING|DISCOVERY|CONFIG|MANUAL" },
                    "content_what": { "type": "string" },
                    "content_why": { "type": "string" },
                    "content_where": { "type": "string" },
                    "content_learned": { "type": "string" }
                },
                "required": ["title", "category", "content_what"]
            }),
        },
        ToolDefinition {
            name: "invok_search_knowledge".to_string(),
            description: "Searches saved knowledge memories by query text and/or category.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "category": { "type": "string" }
                },
                "required": []
            }),
        },
        ToolDefinition {
            name: "invok_delete_knowledge".to_string(),
            description: "Deletes a knowledge memory entry by ID.".to_string(),
            tool_type: "system_tool".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "number" } },
                "required": ["id"]
            }),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_system_tools_gating_respects_allow_llm_import() {
        let disabled = core_system_tools(false);
        let disabled_names: Vec<&str> = disabled.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            disabled_names,
            vec!["invok_guide", "invok_refresh_tool_cache"]
        );

        let enabled = core_system_tools(true);
        let enabled_names: Vec<&str> = enabled.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            enabled_names,
            vec![
                "invok_guide",
                "invok_refresh_tool_cache",
                "invok_import_recipe"
            ]
        );
    }
}
