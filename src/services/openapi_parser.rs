use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

use crate::db::models::{
    ApiKeyLocation, AuthenticationType, DynamicAuthMethod, DynamicAuthPayloadLocation,
    DynamicAuthPayloadType, HttpMethod, ParameterType,
};
use crate::util::sanitizer::clean_description;
use crate::util::yaml_parser::parse_yaml_to_json;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportToolParameterRequest {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub param_type: Option<ParameterType>,
    pub description: Option<String>,
    pub required: Option<bool>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportApiToolRequest {
    pub name: Option<String>,
    pub code: Option<String>,
    pub description: Option<String>,
    pub endpoint_path: Option<String>,
    pub body_payload_template: Option<String>,
    pub http_method: Option<HttpMethod>,
    pub parameters: Option<Vec<ImportToolParameterRequest>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportApiProviderRequest {
    pub name: Option<String>,
    pub code: Option<String>,
    pub base_url: Option<String>,
    pub authentication_type: Option<AuthenticationType>,
    pub api_key_location: Option<ApiKeyLocation>,
    pub api_key_name: Option<String>,
    pub api_key_value: Option<String>,
    pub is_dynamic_auth: Option<bool>,
    pub dynamic_auth_url: Option<String>,
    pub dynamic_auth_method: Option<DynamicAuthMethod>,
    pub dynamic_auth_payload_type: Option<DynamicAuthPayloadType>,
    pub dynamic_auth_payload_location: Option<DynamicAuthPayloadLocation>,
    pub dynamic_auth_payload: Option<String>,
    pub dynamic_auth_token_extraction_path: Option<String>,
    pub dynamic_auth_invalidation_keywords: Option<String>,
    pub custom_headers: Option<BTreeMap<String, String>>,
    pub tools: Option<Vec<ImportApiToolRequest>>,
    pub secondary_api_key_name: Option<String>,
    pub secondary_api_key_value: Option<String>,
    pub secondary_api_key_location: Option<ApiKeyLocation>,
}

pub fn parse_openapi_spec(raw_spec: &str) -> Result<Vec<ImportApiProviderRequest>, String> {
    let trimmed = raw_spec.trim();
    if trimmed.is_empty() {
        return Err("OpenAPI specification is empty".to_string());
    }

    let root: Value = if trimmed.starts_with('{') || trimmed.starts_with('[') {
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid OpenAPI JSON: {e}"))?
    } else {
        parse_yaml_to_json(trimmed).map_err(|e| format!("Invalid OpenAPI YAML: {e}"))?
    };

    let Some(paths_obj) = root.get("paths").and_then(|v| v.as_object()) else {
        return Err("OpenAPI specification missing 'paths' object".to_string());
    };

    let info = root.get("info");
    let provider_name = info
        .and_then(|i| i.get("title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported API")
        .to_string();

    let mut provider_code = slugify(&provider_name);
    if provider_code.is_empty() {
        provider_code = "imported-api".to_string();
    }

    let base_url = extract_base_url(&root);
    let (auth_type, api_key_loc, api_key_name) = parse_security(&root);

    let mut seen_tool_codes: HashSet<String> = HashSet::new();
    let mut tools: Vec<ImportApiToolRequest> = Vec::new();

    const HTTP_METHODS: [(&str, HttpMethod); 8] = [
        ("get", HttpMethod::Get),
        ("post", HttpMethod::Post),
        ("put", HttpMethod::Put),
        ("delete", HttpMethod::Delete),
        ("patch", HttpMethod::Patch),
        ("head", HttpMethod::Head),
        ("options", HttpMethod::Options),
        ("trace", HttpMethod::Trace),
    ];

    for (path_key, path_item) in paths_obj {
        let Some(path_map) = path_item.as_object() else {
            continue;
        };

        for (method_key, http_method) in HTTP_METHODS {
            let Some(op) = path_map.get(method_key).and_then(|v| v.as_object()) else {
                continue;
            };

            let summary = op
                .get("summary")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let tool_name = summary
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("{} {}", http_method.as_str(), path_key));

            let op_id = op
                .get("operationId")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let tool_code = match op_id {
                Some(id) => slugify(id),
                None => slugify(&format!("{}-{}", http_method.as_str(), path_key)),
            };

            if tool_code.is_empty() || !seen_tool_codes.insert(tool_code.clone()) {
                continue;
            }

            let raw_desc = op
                .get("description")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .or(summary)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Llama al endpoint {path_key}"));
            let description = clean_description(Some(&raw_desc));

            let mut params: Vec<ImportToolParameterRequest> = Vec::new();

            if let Some(Value::Array(op_params)) = op.get("parameters") {
                for p_raw in op_params {
                    let mut visited = HashSet::new();
                    let p_node = deref(p_raw, &root, &mut visited);
                    let Some(pname) = p_node
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };

                    let pdesc_raw = p_node
                        .get("description")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| format!("Parameter {pname}"));
                    let pdesc = clean_description(Some(&pdesc_raw));

                    let required = p_node
                        .get("required")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);

                    let schema = p_node.get("schema").unwrap_or(&Value::Null);
                    let ptype = determine_type(schema, &root);

                    let mut s_visited = HashSet::new();
                    let deref_schema = deref(schema, &root, &mut s_visited);
                    let default_val = deref_schema
                        .get("default")
                        .map(json_scalar_to_string)
                        .unwrap_or_default();

                    params.push(ImportToolParameterRequest {
                        name: Some(pname.to_string()),
                        param_type: Some(ptype),
                        description: Some(pdesc),
                        required: Some(required),
                        default_value: Some(default_val),
                    });
                }
            }

            let mut body_template: Option<String> = None;
            if matches!(
                http_method,
                HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
            ) {
                if let Some(rb_raw) = op.get("requestBody") {
                    let mut visited = HashSet::new();
                    let rb = deref(rb_raw, &root, &mut visited);
                    if let Some(content) = rb.get("content").and_then(|v| v.as_object()) {
                        let media = content
                            .get("application/json")
                            .or_else(|| content.get("application/x-www-form-urlencoded"))
                            .or_else(|| content.values().next());

                        if let Some(media_obj) = media {
                            let schema_raw = media_obj.get("schema").unwrap_or(&Value::Null);
                            let mut props_map: Vec<(String, Value)> = Vec::new();
                            let mut req_fields: HashSet<String> = HashSet::new();
                            let mut schema_visited = HashSet::new();
                            collect_schema_properties(
                                schema_raw,
                                &root,
                                &mut props_map,
                                &mut req_fields,
                                &mut schema_visited,
                            );

                            if !props_map.is_empty() {
                                let mut tpl_parts: Vec<String> = Vec::new();
                                for (prop_name, prop_schema_raw) in props_map {
                                    let mut pv = HashSet::new();
                                    let prop_schema = deref(&prop_schema_raw, &root, &mut pv);
                                    let ptype = determine_type(prop_schema, &root);
                                    let is_req = req_fields.contains(&prop_name)
                                        || prop_schema
                                            .get("required")
                                            .and_then(|v| v.as_bool())
                                            .unwrap_or(false);

                                    let pdesc_raw = prop_schema
                                        .get("description")
                                        .and_then(|v| v.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                        .map(ToOwned::to_owned)
                                        .unwrap_or_else(|| format!("Body property {prop_name}"));

                                    let def_val = prop_schema
                                        .get("default")
                                        .map(json_scalar_to_string)
                                        .unwrap_or_default();

                                    params.push(ImportToolParameterRequest {
                                        name: Some(prop_name.clone()),
                                        param_type: Some(ptype),
                                        description: Some(clean_description(Some(&pdesc_raw))),
                                        required: Some(is_req),
                                        default_value: Some(def_val),
                                    });

                                    let key_json = serde_json::to_string(&prop_name)
                                        .unwrap_or_else(|_| format!("\"{prop_name}\""));
                                    if ptype == ParameterType::String {
                                        tpl_parts
                                            .push(format!("{key_json}: \"{{{{{prop_name}}}}}\""));
                                    } else {
                                        tpl_parts.push(format!("{key_json}: {{{{{prop_name}}}}}"));
                                    }
                                }
                                body_template = Some(format!("{{{}}}", tpl_parts.join(", ")));
                            } else {
                                params.push(ImportToolParameterRequest {
                                    name: Some("body".to_string()),
                                    param_type: Some(ParameterType::String),
                                    description: Some("Request Body (JSON string)".to_string()),
                                    required: Some(true),
                                    default_value: Some(String::new()),
                                });
                            }
                        }
                    }
                }
            }

            tools.push(ImportApiToolRequest {
                name: Some(tool_name),
                code: Some(tool_code),
                description: Some(description),
                endpoint_path: Some(path_key.clone()),
                body_payload_template: body_template,
                http_method: Some(http_method),
                parameters: Some(params),
            });
        }
    }

    Ok(vec![ImportApiProviderRequest {
        name: Some(provider_name),
        code: Some(provider_code),
        base_url: Some(base_url),
        authentication_type: Some(auth_type),
        api_key_location: Some(api_key_loc),
        api_key_name: Some(api_key_name),
        api_key_value: Some(String::new()),
        is_dynamic_auth: Some(false),
        dynamic_auth_url: Some(String::new()),
        dynamic_auth_method: Some(DynamicAuthMethod::Post),
        dynamic_auth_payload_type: Some(DynamicAuthPayloadType::Json),
        dynamic_auth_payload_location: Some(DynamicAuthPayloadLocation::Body),
        dynamic_auth_payload: Some(String::new()),
        dynamic_auth_token_extraction_path: Some(String::new()),
        dynamic_auth_invalidation_keywords: Some(
            "invalid_token,token_expired,unauthorized,expired_token".to_string(),
        ),
        custom_headers: Some(BTreeMap::new()),
        tools: Some(tools),
        secondary_api_key_name: Some(String::new()),
        secondary_api_key_value: Some(String::new()),
        secondary_api_key_location: Some(ApiKeyLocation::QueryParameter),
    }])
}

fn extract_base_url(root: &Value) -> String {
    if let Some(url) = root
        .get("servers")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("url"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return url.to_string();
    }

    // Swagger 2.0 fallback
    if let Some(host) = root
        .get("host")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let scheme = root
            .get("schemes")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
            .unwrap_or("https");
        let base_path = root.get("basePath").and_then(|v| v.as_str()).unwrap_or("");
        return format!("{scheme}://{host}{base_path}");
    }

    String::new()
}

fn parse_security(root: &Value) -> (AuthenticationType, ApiKeyLocation, String) {
    let schemes = root
        .get("components")
        .and_then(|c| c.get("securitySchemes"))
        .and_then(|v| v.as_object())
        .or_else(|| root.get("securityDefinitions").and_then(|v| v.as_object()));

    let Some(schemes_map) = schemes.filter(|m| !m.is_empty()) else {
        return (
            AuthenticationType::None,
            ApiKeyLocation::Header,
            String::new(),
        );
    };

    let active_name = root
        .get("security")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_object())
        .and_then(|m| m.keys().next())
        .filter(|k| schemes_map.contains_key(*k));

    let chosen_scheme = active_name
        .and_then(|k| schemes_map.get(k))
        .or_else(|| schemes_map.values().next());

    let Some(scheme_obj) = chosen_scheme else {
        return (
            AuthenticationType::None,
            ApiKeyLocation::Header,
            String::new(),
        );
    };

    let stype = scheme_obj
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match stype.as_str() {
        "apikey" => {
            let key_name = scheme_obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let loc = match scheme_obj
                .get("in")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "query" => ApiKeyLocation::QueryParameter,
                _ => ApiKeyLocation::Header,
            };
            let desc_lower = scheme_obj
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let auth_type = if key_name.eq_ignore_ascii_case("authorization")
                && desc_lower.contains("bearer")
            {
                AuthenticationType::BearerToken
            } else {
                AuthenticationType::ApiKey
            };
            (auth_type, loc, key_name)
        }
        "http" => {
            let http_scheme = scheme_obj
                .get("scheme")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if http_scheme == "bearer" {
                (
                    AuthenticationType::BearerToken,
                    ApiKeyLocation::Header,
                    "Authorization".to_string(),
                )
            } else if http_scheme == "basic" {
                (
                    AuthenticationType::BasicAuth,
                    ApiKeyLocation::Header,
                    "Authorization".to_string(),
                )
            } else {
                (
                    AuthenticationType::None,
                    ApiKeyLocation::Header,
                    String::new(),
                )
            }
        }
        "basic" => (
            AuthenticationType::BasicAuth,
            ApiKeyLocation::Header,
            "Authorization".to_string(),
        ),
        "oauth2" => (
            AuthenticationType::Oauth2AuthorizationCode,
            ApiKeyLocation::Header,
            "Authorization".to_string(),
        ),
        _ => (
            AuthenticationType::None,
            ApiKeyLocation::Header,
            String::new(),
        ),
    }
}

fn deref<'a>(node: &'a Value, root: &'a Value, visited: &mut HashSet<String>) -> &'a Value {
    let mut cur = node;
    while let Some(ref_str) = cur.get("$ref").and_then(|v| v.as_str()) {
        if !ref_str.starts_with("#/") || !visited.insert(ref_str.to_string()) {
            break;
        }
        let pointer = &ref_str[1..];
        let Some(target) = root.pointer(pointer) else {
            break;
        };
        cur = target;
    }
    cur
}

fn collect_schema_properties(
    schema_raw: &Value,
    root: &Value,
    out_props: &mut Vec<(String, Value)>,
    out_required: &mut HashSet<String>,
    visited: &mut HashSet<String>,
) {
    let schema = deref(schema_raw, root, visited);

    if let Some(Value::Array(req_arr)) = schema.get("required") {
        for r in req_arr {
            if let Some(s) = r.as_str() {
                out_required.insert(s.to_string());
            }
        }
    }

    if let Some(Value::Object(props)) = schema.get("properties") {
        for (k, v) in props {
            if !out_props.iter().any(|(existing, _)| existing == k) {
                out_props.push((k.clone(), v.clone()));
            }
        }
    }

    for key in ["allOf", "anyOf", "oneOf"] {
        if let Some(Value::Array(sub_arr)) = schema.get(key) {
            for sub in sub_arr {
                collect_schema_properties(sub, root, out_props, out_required, visited);
            }
        }
    }
}

fn determine_type(schema_raw: &Value, root: &Value) -> ParameterType {
    let mut visited = HashSet::new();
    determine_type_inner(schema_raw, root, &mut visited)
}

fn determine_type_inner(
    schema_raw: &Value,
    root: &Value,
    visited: &mut HashSet<String>,
) -> ParameterType {
    let schema = deref(schema_raw, root, visited);

    if let Some(t) = schema.get("type").and_then(|v| v.as_str()) {
        return match t.to_ascii_lowercase().as_str() {
            "integer" | "number" => ParameterType::Number,
            "boolean" => ParameterType::Boolean,
            "array" => ParameterType::Array,
            "object" => ParameterType::Object,
            "string" => {
                let fmt = schema.get("format").and_then(|v| v.as_str()).unwrap_or("");
                if fmt.eq_ignore_ascii_case("binary") {
                    ParameterType::File
                } else {
                    ParameterType::String
                }
            }
            _ => ParameterType::String,
        };
    }

    if schema.get("properties").is_some() {
        return ParameterType::Object;
    }
    if schema.get("items").is_some() {
        return ParameterType::Array;
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(first) = schema
            .get(key)
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
        {
            return determine_type_inner(first, root, visited);
        }
    }
    ParameterType::String
}

fn json_scalar_to_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn slugify(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

#[allow(dead_code)]
fn _keep_map_import(_: Map<String, Value>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openapi_3_yaml_with_ref_and_body_template() {
        let spec = r#"
openapi: 3.0.1
info:
  title: CRM Orders API
servers:
  - url: https://crm.example.com/api
components:
  securitySchemes:
    bearerAuth:
      type: http
      scheme: bearer
  schemas:
    OrderInput:
      type: object
      required:
        - customerId
      properties:
        customerId:
          type: string
          description: Customer ID
        amount:
          type: number
paths:
  /orders/{orderId}:
    post:
      operationId: createOrder
      summary: Create or update order
      parameters:
        - name: orderId
          in: path
          required: true
          schema:
            type: string
      requestBody:
        content:
          application/json:
            schema:
              $ref: '#/components/schemas/OrderInput'
"#;
        let providers = parse_openapi_spec(spec).unwrap();
        assert_eq!(providers.len(), 1);
        let p = &providers[0];
        assert_eq!(p.code.as_deref(), Some("crm-orders-api"));
        assert_eq!(p.base_url.as_deref(), Some("https://crm.example.com/api"));
        assert_eq!(p.authentication_type, Some(AuthenticationType::BearerToken));

        let tools = p.tools.as_ref().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].code.as_deref(), Some("createorder"));
        let tpl = tools[0].body_payload_template.as_deref().unwrap();
        assert!(tpl.contains("\"customerId\": \"{{customerId}}\""));
        assert!(tpl.contains("\"amount\": {{amount}}"));
    }

    #[test]
    fn parses_swagger_2_json() {
        let spec = r#"{
            "swagger": "2.0",
            "info": { "title": "Legacy ERP" },
            "host": "erp.internal",
            "basePath": "/v2",
            "schemes": ["https"],
            "securityDefinitions": {
                "api_key": { "type": "apiKey", "name": "X-ERP-Key", "in": "header" }
            },
            "paths": {
                "/invoices": {
                    "get": {
                        "summary": "List invoices"
                    }
                }
            }
        }"#;
        let providers = parse_openapi_spec(spec).unwrap();
        assert_eq!(
            providers[0].base_url.as_deref(),
            Some("https://erp.internal/v2")
        );
        assert_eq!(
            providers[0].authentication_type,
            Some(AuthenticationType::ApiKey)
        );
        assert_eq!(providers[0].api_key_name.as_deref(), Some("X-ERP-Key"));
        assert_eq!(
            providers[0].tools.as_ref().unwrap()[0].code.as_deref(),
            Some("get-invoices")
        );
    }
}
