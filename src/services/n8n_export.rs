use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::error::AppError;
use crate::services::export::{ExportApiProviderDto, ExportApiToolDto, ExportService};

const AUTH_NODE_X: i64 = 140;
const NODE_X_START: i64 = 460;
const NODE_Y_START: i64 = 240;
const NODE_X_GAP: i64 = 300;
const NODE_Y_GAP: i64 = 200;
const NODES_PER_COLUMN: i64 = 4;

#[derive(Clone)]
pub struct N8nWorkflowExportService {
    export: ExportService,
}

impl N8nWorkflowExportService {
    pub fn new(export: ExportService) -> Self {
        Self { export }
    }

    pub async fn export_direct_workflow(
        &self,
        tenant_id: &str,
        provider_ids: Option<&[i64]>,
        workflow_name: Option<&str>,
    ) -> Result<Value, AppError> {
        let providers = self
            .export
            .export_providers(tenant_id, provider_ids)
            .await?;
        Ok(build_n8n_workflow_json(&providers, workflow_name))
    }
}

pub fn build_n8n_workflow_json(
    providers: &[ExportApiProviderDto],
    workflow_name: Option<&str>,
) -> Value {
    let wf_name = workflow_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Invok — Direct API Export");

    let mut nodes: Vec<Value> = Vec::new();
    let mut connections = Map::new();

    let dyn_count = providers.iter().filter(|p| p.is_dynamic_auth).count();
    nodes.push(build_sticky_note(providers.len(), dyn_count));

    let mut tool_index: i64 = 0;

    for provider in providers {
        let mut auth_node_name: Option<String> = None;
        let mut connected_tools: Vec<Value> = Vec::new();

        if provider.is_dynamic_auth {
            let pname = provider.name.as_deref().unwrap_or("Provider");
            let aname = sanitize_node_name(&format!("Auth — {pname}"));
            let auth_col = tool_index / NODES_PER_COLUMN;
            let auth_row = tool_index % NODES_PER_COLUMN;
            let ax = AUTH_NODE_X + auth_col * (NODE_X_GAP + NODE_X_START);
            let ay = NODE_Y_START + auth_row * NODE_Y_GAP;

            nodes.push(build_dynamic_auth_node(provider, &aname, ax, ay));
            auth_node_name = Some(aname);
        }

        let token_expr = auth_node_name.as_deref().map(|aname| {
            build_token_expression(
                aname,
                provider.dynamic_auth_token_extraction_path.as_deref(),
            )
        });

        for tool in &provider.tools {
            let col = tool_index / NODES_PER_COLUMN;
            let row = tool_index % NODES_PER_COLUMN;
            let x = NODE_X_START + col * NODE_X_GAP;
            let y = NODE_Y_START + row * NODE_Y_GAP;
            tool_index += 1;

            let pname = provider.name.as_deref().unwrap_or("Provider");
            let tname = tool
                .name
                .as_deref()
                .or(tool.code.as_deref())
                .unwrap_or("Tool");
            let node_name = sanitize_node_name(&format!("{pname} — {tname}"));

            nodes.push(build_tool_node(
                provider,
                tool,
                &node_name,
                x,
                y,
                token_expr.as_deref(),
            ));

            if auth_node_name.is_some() {
                connected_tools.push(json!({
                    "node": node_name,
                    "type": "main",
                    "index": 0
                }));
            }
        }

        if let Some(aname) = auth_node_name {
            if !connected_tools.is_empty() {
                connections.insert(
                    aname,
                    json!({
                        "main": [connected_tools]
                    }),
                );
            }
        }
    }

    json!({
        "name": wf_name,
        "nodes": nodes,
        "connections": connections,
        "active": false,
        "settings": { "executionOrder": "v1" },
        "versionId": Uuid::new_v4().to_string(),
        "meta": {
            "generatedBy": "Invok",
            "note": "Credentials are masked. Fill in placeholder values before running."
        }
    })
}

fn build_sticky_note(provider_count: usize, dynamic_count: usize) -> Value {
    let mut content = format!(
        "## Invok Export — Direct n8n Workflow\n\n\
         - **Providers:** {provider_count}\n\
         - Replace masked placeholders (`<YOUR_API_KEY>`, `<YOUR_SECONDARY_KEY>`, `<YOUR_DYNAMIC_AUTH>`) before running.\n\
         - Path parameters are mapped to `{{{{ $json.<param> }}}}`."
    );
    if dynamic_count > 0 {
        content.push_str(&format!(
            "\n- **Dynamic Auth providers:** {dynamic_count} (pre-nodes fetch bearer tokens and wire into tool nodes)."
        ));
    }

    json!({
        "id": Uuid::new_v4().to_string(),
        "name": "Invok Export — Read Me",
        "type": "n8n-nodes-base.stickyNote",
        "typeVersion": 1,
        "position": [AUTH_NODE_X - 160, NODE_Y_START - 100],
        "parameters": {
            "content": content,
            "height": 400,
            "width": 560
        }
    })
}

fn build_dynamic_auth_node(provider: &ExportApiProviderDto, name: &str, x: i64, y: i64) -> Value {
    let method = provider.dynamic_auth_method.as_deref().unwrap_or("POST");
    let url = provider.dynamic_auth_url.as_deref().unwrap_or("");
    let loc = provider
        .dynamic_auth_payload_location
        .as_deref()
        .unwrap_or("BODY");
    let ptype = provider
        .dynamic_auth_payload_type
        .as_deref()
        .unwrap_or("JSON");

    let entries: Vec<Value> = provider
        .dynamic_auth_payload
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| match v {
            Value::Object(map) => Some(
                map.keys()
                    .map(|k| json!({ "name": k, "value": "<YOUR_DYNAMIC_AUTH>" }))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default();

    let mut params = Map::new();
    params.insert("method".to_string(), Value::String(method.to_string()));
    params.insert("url".to_string(), Value::String(url.to_string()));
    params.insert(
        "authentication".to_string(),
        Value::String("none".to_string()),
    );

    match loc {
        "QUERY_PARAMETERS" => {
            params.insert("sendBody".to_string(), Value::Bool(false));
            params.insert("sendQuery".to_string(), Value::Bool(!entries.is_empty()));
            if !entries.is_empty() {
                params.insert(
                    "queryParameters".to_string(),
                    json!({ "parameters": entries }),
                );
            }
            params.insert("sendHeaders".to_string(), Value::Bool(false));
        }
        "HEADERS" => {
            params.insert("sendBody".to_string(), Value::Bool(false));
            params.insert("sendQuery".to_string(), Value::Bool(false));
            params.insert("sendHeaders".to_string(), Value::Bool(!entries.is_empty()));
            if !entries.is_empty() {
                params.insert(
                    "headerParameters".to_string(),
                    json!({ "parameters": entries }),
                );
            }
        }
        _ => {
            params.insert("sendQuery".to_string(), Value::Bool(false));
            params.insert("sendHeaders".to_string(), Value::Bool(false));
            if !entries.is_empty() {
                params.insert("sendBody".to_string(), Value::Bool(true));
                let ct = if ptype == "FORM_DATA" {
                    "form-urlencoded"
                } else {
                    "json"
                };
                params.insert("contentType".to_string(), Value::String(ct.to_string()));
                params.insert(
                    "bodyParameters".to_string(),
                    json!({ "parameters": entries }),
                );
            } else {
                params.insert("sendBody".to_string(), Value::Bool(false));
            }
        }
    }
    params.insert("options".to_string(), json!({}));

    json!({
        "id": Uuid::new_v4().to_string(),
        "name": name,
        "type": "n8n-nodes-base.httpRequest",
        "typeVersion": 4.2,
        "position": [x, y],
        "parameters": params
    })
}

fn build_tool_node(
    provider: &ExportApiProviderDto,
    tool: &ExportApiToolDto,
    node_name: &str,
    x: i64,
    y: i64,
    dynamic_token_expr: Option<&str>,
) -> Value {
    let method = tool.http_method.as_deref().unwrap_or("GET");
    let is_get = method == "GET" || method == "DELETE";

    let mut url = provider.base_url.trim_end_matches('/').to_string();
    if let Some(ep) = tool
        .endpoint_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if ep.starts_with('/') {
            url.push_str(ep);
        } else {
            url.push('/');
            url.push_str(ep);
        }
    }

    let ep_raw = tool.endpoint_path.as_deref().unwrap_or("");
    for p in &tool.parameters {
        if let Some(ref pname) = p.name {
            let ph = format!("{{{pname}}}");
            let n8n_expr = format!("{{{{ $json.{pname} }}}}");
            url = url.replace(&ph, &n8n_expr);
        }
    }

    let mut params = Map::new();
    params.insert("method".to_string(), Value::String(method.to_string()));
    params.insert("url".to_string(), Value::String(url));

    if !provider.is_dynamic_auth && provider.authentication_type.as_deref() == Some("BASIC_AUTH") {
        params.insert(
            "authentication".to_string(),
            Value::String("genericCredentialType".to_string()),
        );
        params.insert(
            "genericAuthType".to_string(),
            Value::String("httpBasicAuth".to_string()),
        );
        params.insert(
            "_authHint".to_string(),
            json!({
                "note": "Create an 'HTTP Basic Auth' credential in n8n with your username and password.",
                "username": "<YOUR_USERNAME>",
                "password": "<YOUR_PASSWORD>"
            }),
        );
    } else {
        params.insert(
            "authentication".to_string(),
            Value::String("none".to_string()),
        );
    }

    // Headers
    let mut headers: Vec<Value> = Vec::new();
    if let Some(ref ch) = provider.custom_headers {
        for (k, v) in ch {
            headers.push(json!({ "name": k, "value": v }));
        }
    }
    if provider.secondary_api_key_location.as_deref() == Some("HEADER") {
        if let Some(ref sname) = provider.secondary_api_key_name {
            headers.push(json!({ "name": sname, "value": "<YOUR_SECONDARY_KEY>" }));
        }
    }
    if let Some(expr) = dynamic_token_expr {
        headers.push(json!({ "name": "Authorization", "value": format!("Bearer {expr}") }));
    } else if provider.authentication_type.as_deref() == Some("API_KEY")
        && provider.api_key_location.as_deref() == Some("HEADER")
    {
        if let Some(ref kname) = provider.api_key_name {
            headers.push(json!({ "name": kname, "value": "<YOUR_API_KEY>" }));
        }
    } else if provider.authentication_type.as_deref() == Some("BEARER_TOKEN") {
        headers.push(json!({ "name": "Authorization", "value": "Bearer <YOUR_API_KEY>" }));
    }

    params.insert("sendHeaders".to_string(), Value::Bool(!headers.is_empty()));
    if !headers.is_empty() {
        params.insert(
            "headerParameters".to_string(),
            json!({ "parameters": headers }),
        );
    }

    // Query params
    let mut query: Vec<Value> = Vec::new();
    if is_get {
        for p in &tool.parameters {
            if let Some(ref pname) = p.name {
                if !ep_raw.contains(&format!("{{{pname}}}")) {
                    query.push(json!({ "name": pname, "value": "" }));
                }
            }
        }
    }
    if provider.authentication_type.as_deref() == Some("API_KEY")
        && provider.api_key_location.as_deref() == Some("QUERY_PARAMETER")
    {
        if let Some(ref kname) = provider.api_key_name {
            query.push(json!({ "name": kname, "value": "<YOUR_API_KEY>" }));
        }
    }
    if provider.secondary_api_key_location.as_deref() == Some("QUERY_PARAMETER") {
        if let Some(ref sname) = provider.secondary_api_key_name {
            query.push(json!({ "name": sname, "value": "<YOUR_SECONDARY_KEY>" }));
        }
    }

    params.insert("sendQuery".to_string(), Value::Bool(!query.is_empty()));
    if !query.is_empty() {
        params.insert(
            "queryParameters".to_string(),
            json!({ "parameters": query }),
        );
    }

    // Body params (only for non-GET/DELETE)
    if !is_get {
        if !tool.parameters.is_empty() {
            let mut body_entries: Vec<Value> = Vec::new();
            for p in &tool.parameters {
                if let Some(ref pname) = p.name {
                    if !ep_raw.contains(&format!("{{{pname}}}")) {
                        body_entries.push(json!({ "name": pname, "value": "" }));
                    }
                }
            }
            if provider.authentication_type.as_deref() == Some("API_KEY")
                && provider.api_key_location.as_deref() == Some("IN_BODY")
            {
                if let Some(ref kname) = provider.api_key_name {
                    body_entries.push(json!({ "name": kname, "value": "<YOUR_API_KEY>" }));
                }
            }
            if provider.secondary_api_key_location.as_deref() == Some("IN_BODY") {
                if let Some(ref sname) = provider.secondary_api_key_name {
                    body_entries.push(json!({ "name": sname, "value": "<YOUR_SECONDARY_KEY>" }));
                }
            }
            params.insert("sendBody".to_string(), Value::Bool(true));
            params.insert("contentType".to_string(), Value::String("json".to_string()));
            params.insert(
                "bodyParameters".to_string(),
                json!({ "parameters": body_entries }),
            );
        } else {
            params.insert("sendBody".to_string(), Value::Bool(false));
        }
    }

    params.insert("options".to_string(), json!({}));

    json!({
        "id": Uuid::new_v4().to_string(),
        "name": node_name,
        "type": "n8n-nodes-base.httpRequest",
        "typeVersion": 4.2,
        "position": [x, y],
        "parameters": params
    })
}

fn build_token_expression(auth_node_name: &str, extraction_path: Option<&str>) -> String {
    let Some(path) = extraction_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return format!("{{{{ $('{auth_node_name}').item.json }}}}");
    };
    let mut expr = format!("$('{auth_node_name}').item.json");
    for seg in path.split('.') {
        expr.push_str(&format!("[\"{seg}\"]"));
    }
    format!("{{{{ {expr} }}}}")
}

pub fn sanitize_node_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|&c| c != '"' && c != '\'' && c != '<' && c != '>')
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return "Unnamed Node".to_string();
    }
    let truncated: String = trimmed.chars().take(60).collect();
    truncated.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::export::{ExportApiToolDto, ExportToolParameterDto};

    #[test]
    fn generates_dynamic_auth_connections_and_path_expressions() {
        let p = ExportApiProviderDto {
            id: 1,
            name: Some("ERP".to_string()),
            code: Some("erp".to_string()),
            base_url: "https://erp.example.com".to_string(),
            authentication_type: Some("BEARER_TOKEN".to_string()),
            api_key_location: Some("HEADER".to_string()),
            api_key_name: None,
            api_key_value: None,
            secondary_api_key_name: None,
            secondary_api_key_value: None,
            secondary_api_key_location: None,
            is_dynamic_auth: true,
            dynamic_auth_url: Some("https://erp.example.com/login".to_string()),
            dynamic_auth_method: Some("POST".to_string()),
            dynamic_auth_payload_type: Some("JSON".to_string()),
            dynamic_auth_payload_location: Some("BODY".to_string()),
            dynamic_auth_payload: Some(r#"{"user":"<YOUR_DYNAMIC_AUTH>"}"#.to_string()),
            dynamic_auth_token_extraction_path: Some("data.token".to_string()),
            dynamic_auth_invalidation_keywords: None,
            custom_headers: None,
            tools: vec![ExportApiToolDto {
                name: Some("Get Order".to_string()),
                code: Some("get_order".to_string()),
                description: None,
                endpoint_path: Some("/orders/{orderId}".to_string()),
                body_payload_template: None,
                http_method: Some("GET".to_string()),
                parameters: vec![ExportToolParameterDto {
                    name: Some("orderId".to_string()),
                    param_type: Some("STRING".to_string()),
                    description: None,
                    required: Some(true),
                    default_value: None,
                }],
            }],
        };

        let wf = build_n8n_workflow_json(&[p], None);
        assert_eq!(wf["name"], "Invok — Direct API Export");
        let nodes = wf["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 3); // sticky + auth + tool
        assert_eq!(nodes[1]["name"], "Auth — ERP");
        assert_eq!(nodes[2]["name"], "ERP — Get Order");
        assert_eq!(
            nodes[2]["parameters"]["url"],
            "https://erp.example.com/orders/{{ $json.orderId }}"
        );
        assert_eq!(
            wf["connections"]["Auth — ERP"]["main"][0][0]["node"],
            "ERP — Get Order"
        );
    }
}
