use serde_json::{json, Map, Value};

use crate::db::models::ParameterType;
use crate::error::AppError;
use crate::middleware::context::{scope_allows_api_tool, TokenScope};
use crate::services::quota::QuotaService;
use crate::services::tool_cache::{CachedTool, ToolCacheManager};

#[derive(Clone)]
pub struct OpenApiService {
    quota: QuotaService,
    tool_cache: ToolCacheManager,
}

impl OpenApiService {
    pub fn new(quota: QuotaService, tool_cache: ToolCacheManager) -> Self {
        Self { quota, tool_cache }
    }

    pub async fn generate_openapi_spec(
        &self,
        tenant_id: &str,
        scope: Option<&TokenScope>,
        server_url: &str,
    ) -> Result<Value, AppError> {
        self.quota.check_export_allowed(tenant_id).await?;
        let cached = self.tool_cache.get_all_cached_tools(tenant_id).await?;
        Ok(build_openapi_json(&cached, scope, server_url))
    }
}

pub fn build_openapi_json(
    tools: &[CachedTool],
    scope: Option<&TokenScope>,
    server_url: &str,
) -> Value {
    let mut paths = Map::new();

    for ct in tools {
        let Some(ref code) = ct.tool.code else {
            continue;
        };
        if !scope_allows_api_tool(scope, code, ct.tool.http_method.as_deref()) {
            continue;
        }

        let mut op = Map::new();
        op.insert(
            "summary".to_string(),
            Value::String(ct.tool.name.clone().unwrap_or_else(|| code.clone())),
        );
        op.insert(
            "description".to_string(),
            Value::String(ct.tool.description.clone().unwrap_or_default()),
        );
        op.insert("operationId".to_string(), Value::String(code.clone()));

        if !ct.parameters.is_empty() {
            let mut props = Map::new();
            let mut required: Vec<Value> = Vec::new();

            for p in &ct.parameters {
                if !p.enabled {
                    continue;
                }
                let Some(ref pname) = p.name else {
                    continue;
                };
                let mut prop_obj = Map::new();
                let schema_type = match p.param_type.as_deref().and_then(ParameterType::from_db) {
                    Some(ParameterType::Number) => "number",
                    Some(ParameterType::Boolean) => "boolean",
                    Some(ParameterType::Object) => "object",
                    Some(ParameterType::Array) => "array",
                    _ => "string",
                };
                prop_obj.insert("type".to_string(), Value::String(schema_type.to_string()));
                if let Some(ref desc) = p.description {
                    prop_obj.insert("description".to_string(), Value::String(desc.clone()));
                }
                if let Some(ref def) = p.default_value {
                    if !def.trim().is_empty() {
                        prop_obj.insert("default".to_string(), Value::String(def.clone()));
                    }
                }
                props.insert(pname.clone(), Value::Object(prop_obj));

                if p.required == Some(true) {
                    required.push(Value::String(pname.clone()));
                }
            }

            let mut schema = Map::new();
            schema.insert("type".to_string(), Value::String("object".to_string()));
            schema.insert("properties".to_string(), Value::Object(props));
            if !required.is_empty() {
                schema.insert("required".to_string(), Value::Array(required));
            }

            op.insert(
                "requestBody".to_string(),
                json!({
                    "required": true,
                    "content": {
                        "application/json": {
                            "schema": schema
                        }
                    }
                }),
            );
        }

        op.insert(
            "responses".to_string(),
            json!({
                "200": {
                    "description": "Successful execution",
                    "content": {
                        "application/json": {
                            "schema": { "type": "object" }
                        }
                    }
                }
            }),
        );

        let mut path_item = Map::new();
        path_item.insert("post".to_string(), Value::Object(op));
        paths.insert(format!("/api/v1/execute/{code}"), Value::Object(path_item));
    }

    json!({
        "openapi": "3.0.1",
        "info": {
            "title": "Invok Dynamic APIs",
            "description": "Dynamically compiled OpenAPI specification for automation platforms (n8n, Make, Zapier)",
            "version": "1.0.0"
        },
        "servers": [{ "url": server_url }],
        "components": {
            "securitySchemes": {
                "apiKeyAuth": {
                    "type": "apiKey",
                    "in": "header",
                    "name": "X-Invok-Token"
                }
            }
        },
        "security": [{ "apiKeyAuth": [] }],
        "paths": paths
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::{ApiProvider, ApiTool, ToolParameter};

    #[test]
    fn generates_openapi_spec_with_invok_header() {
        let ct = CachedTool {
            tool: ApiTool {
                id: 1,
                tenant_id: "t".to_string(),
                code: Some("weather".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("Weather".to_string()),
                description: Some("Get weather".to_string()),
                provider_id: 1,
                endpoint_path: Some("/forecast".to_string()),
                http_method: Some("GET".to_string()),
                last_health_check: None,
                healthy: true,
                body_payload_template: None,
                is_exportable: true,
            },
            provider: ApiProvider {
                id: 1,
                tenant_id: "t".to_string(),
                code: Some("p".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("OM".to_string()),
                base_url: "https://api.example.com".to_string(),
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
                is_exportable: true,
                secondary_api_key_name: None,
                secondary_api_key_value: None,
                secondary_api_key_location: None,
            },
            parameters: vec![ToolParameter {
                id: 10,
                tenant_id: "t".to_string(),
                code: Some("c".to_string()),
                enabled: true,
                created_at: None,
                updated_at: None,
                name: Some("lat".to_string()),
                param_type: Some("NUMBER".to_string()),
                description: Some("Lat".to_string()),
                required: Some(true),
                default_value: Some("-34.6".to_string()),
                api_tool_id: Some(1),
            }],
        };

        let spec = build_openapi_json(&[ct], None, "http://localhost:8080");
        assert_eq!(spec["openapi"], "3.0.1");
        assert_eq!(
            spec["components"]["securitySchemes"]["apiKeyAuth"]["name"],
            "X-Invok-Token"
        );
        assert!(spec["paths"]["/api/v1/execute/weather"]["post"].is_object());
    }
}
