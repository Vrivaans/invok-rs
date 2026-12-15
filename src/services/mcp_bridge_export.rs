use serde_json::{json, Value};

use crate::error::AppError;
use crate::services::export::{ExportApiProviderDto, ExportService};
use crate::util::zip_writer::ZipBuilder;

const BRIDGE_VERSION: &str = "1.0.0";

const TEMPLATE_FILES: &[(&str, &str)] = &[
    (
        "go.mod",
        include_str!("../../assets/mcp-bridge-template/go.mod"),
    ),
    (
        "main.go",
        include_str!("../../assets/mcp-bridge-template/main.go"),
    ),
    (
        "README.md",
        include_str!("../../assets/mcp-bridge-template/README.md"),
    ),
    (
        ".gitignore",
        include_str!("../../assets/mcp-bridge-template/gitignore.txt"),
    ),
    (
        "internal/recipe/recipe.go",
        include_str!("../../assets/mcp-bridge-template/internal/recipe/recipe.go"),
    ),
    (
        "internal/mcp/protocol.go",
        include_str!("../../assets/mcp-bridge-template/internal/mcp/protocol.go"),
    ),
    (
        "internal/mcp/toolslist.go",
        include_str!("../../assets/mcp-bridge-template/internal/mcp/toolslist.go"),
    ),
    (
        "internal/mcp/handler.go",
        include_str!("../../assets/mcp-bridge-template/internal/mcp/handler.go"),
    ),
    (
        "internal/mcp/handler_test.go",
        include_str!("../../assets/mcp-bridge-template/internal/mcp/handler_test.go"),
    ),
    (
        "internal/server/http.go",
        include_str!("../../assets/mcp-bridge-template/internal/server/http.go"),
    ),
    (
        "internal/server/stdio.go",
        include_str!("../../assets/mcp-bridge-template/internal/server/stdio.go"),
    ),
    (
        "internal/executor/executor.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/executor.go"),
    ),
    (
        "internal/executor/auth.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/auth.go"),
    ),
    (
        "internal/executor/dynamicauth.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/dynamicauth.go"),
    ),
    (
        "internal/executor/template.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/template.go"),
    ),
    (
        "internal/executor/template_test.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/template_test.go"),
    ),
    (
        "internal/executor/executor_test.go",
        include_str!("../../assets/mcp-bridge-template/internal/executor/executor_test.go"),
    ),
];

pub struct BridgeBundle {
    pub binary_name: String,
    pub zip_filename: String,
    pub zip_bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct McpBridgeExportService {
    export: ExportService,
}

impl McpBridgeExportService {
    pub fn new(export: ExportService) -> Self {
        Self { export }
    }

    pub async fn export_bundle(
        &self,
        tenant_id: &str,
        provider_ids: Option<&[i64]>,
        company_name: Option<&str>,
    ) -> Result<BridgeBundle, AppError> {
        let providers = self
            .export
            .export_providers(tenant_id, provider_ids)
            .await?;
        build_bundle_from_providers(&providers, company_name)
    }
}

pub fn build_bundle_from_providers(
    providers: &[ExportApiProviderDto],
    company_name: Option<&str>,
) -> Result<BridgeBundle, AppError> {
    validate_providers(providers)?;

    let server_name = company_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Invok");
    let binary_name = derive_binary_name(server_name);
    let zip_filename = format!("{binary_name}-server.zip");

    let mut zb = ZipBuilder::new();
    for (rel_path, content) in TEMPLATE_FILES {
        let final_content = if *rel_path == "README.md" {
            content
                .replace("{{INVOK_SERVER_NAME}}", server_name)
                .replace("{{INVOK_BINARY_NAME}}", &binary_name)
                .replace("{{INVOK_VERSION}}", BRIDGE_VERSION)
        } else {
            (*content).to_string()
        };
        zb.add_file(
            format!("{binary_name}/{rel_path}"),
            final_content.as_bytes(),
        );
    }

    let recipe_json = build_recipe_json(server_name, providers)?;
    zb.add_file(format!("{binary_name}/recipe.json"), recipe_json.as_bytes());

    let env_example = build_env_example(server_name, providers);
    zb.add_file(
        format!("{binary_name}/.env.example"),
        env_example.as_bytes(),
    );

    Ok(BridgeBundle {
        binary_name,
        zip_filename,
        zip_bytes: zb.finish(),
    })
}

fn validate_providers(providers: &[ExportApiProviderDto]) -> Result<(), AppError> {
    if providers.is_empty() {
        return Err(AppError::BadRequest(
            "No exportable providers found. Mark providers and tools as exportable first."
                .to_string(),
        ));
    }

    let oauth_names: Vec<String> = providers
        .iter()
        .filter(|p| p.authentication_type.as_deref() == Some("OAUTH2_AUTHORIZATION_CODE"))
        .map(|p| {
            p.name
                .clone()
                .or_else(|| p.code.clone())
                .unwrap_or_else(|| "Provider".to_string())
        })
        .collect();
    if !oauth_names.is_empty() {
        return Err(AppError::BadRequest(format!(
            "OAuth2 providers are not supported by the standalone MCP bridge (use the Invok gateway): {}",
            oauth_names.join(", ")
        )));
    }

    let mut file_tools: Vec<String> = Vec::new();
    for p in providers {
        for t in &p.tools {
            if t.parameters.iter().any(|param| {
                param
                    .param_type
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case("FILE"))
                    .unwrap_or(false)
            }) {
                file_tools.push(
                    t.code
                        .clone()
                        .or_else(|| t.name.clone())
                        .unwrap_or_else(|| "tool".to_string()),
                );
            }
        }
    }
    if !file_tools.is_empty() {
        return Err(AppError::BadRequest(format!(
            "Tools with FILE parameters are not supported by the standalone MCP bridge: {}",
            file_tools.join(", ")
        )));
    }

    Ok(())
}

pub fn derive_binary_name(server_name: &str) -> String {
    let lower = server_name.to_ascii_lowercase();
    let mut slug = String::with_capacity(lower.len());
    let mut prev_dash = false;
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    let clean = slug.trim_matches('-');
    let base = if clean.is_empty() { "invok" } else { clean };
    if base == "mcp" || base.ends_with("-mcp") {
        base.to_string()
    } else {
        format!("{base}-mcp")
    }
}

pub fn env_prefix(code: Option<&str>) -> String {
    let Some(raw) = code.map(str::trim).filter(|s| !s.is_empty()) else {
        return "PROVIDER".to_string();
    };
    let mapped: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = mapped.trim_matches('_');
    if trimmed.is_empty() {
        "PROVIDER".to_string()
    } else {
        trimmed.to_string()
    }
}

fn build_recipe_json(
    server_name: &str,
    providers: &[ExportApiProviderDto],
) -> Result<String, AppError> {
    let doc = json!({
        "serverName": server_name,
        "version": BRIDGE_VERSION,
        "providers": providers
    });
    serde_json::to_string_pretty(&doc).map_err(|e| AppError::Internal(e.to_string()))
}

fn build_env_example(server_name: &str, providers: &[ExportApiProviderDto]) -> String {
    let mut out = format!(
        "# Credentials for the {server_name} MCP server.\n\
         # Copy this file to .env and fill in the values. Never commit .env.\n\n\
         # Optional: protect the Streamable HTTP endpoint with a token.\n\
         # Clients must send it as 'Authorization: Bearer <token>' or 'X-MCP-Token'.\n\
         #MCP_ACCESS_TOKEN=\n"
    );

    for p in providers {
        let prefix = env_prefix(p.code.as_deref());
        let pname = p.name.as_deref().unwrap_or("Provider");
        out.push_str(&format!("\n# --- {pname} ({}) ---\n", p.base_url));

        match p.authentication_type.as_deref() {
            Some("API_KEY") => {
                out.push_str(&format!("{prefix}_API_KEY=\n"));
            }
            Some("BEARER_TOKEN") => {
                out.push_str("# Bearer token (sent as 'Authorization: Bearer <value>')\n");
                out.push_str(&format!("{prefix}_API_KEY=\n"));
            }
            Some("BASIC_AUTH") => {
                out.push_str(
                    "# Base64 of 'user:password' (sent as 'Authorization: Basic <value>')\n",
                );
                out.push_str(&format!("{prefix}_API_KEY=\n"));
            }
            _ => {}
        }

        if p.secondary_api_key_name
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            out.push_str(&format!("{prefix}_SECONDARY_API_KEY=\n"));
        }

        if p.is_dynamic_auth {
            if let Some(ref payload_str) = p.dynamic_auth_payload {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(payload_str) {
                    if !map.is_empty() {
                        let url = p.dynamic_auth_url.as_deref().unwrap_or("");
                        out.push_str(&format!(
                            "# Dynamic auth credentials (token endpoint: {url})\n"
                        ));
                        for k in map.keys() {
                            let key_env = env_prefix(Some(k));
                            out.push_str(&format!("{prefix}_DYN_{key_env}=\n"));
                        }
                    }
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::export::{ExportApiToolDto, ExportToolParameterDto};

    #[test]
    fn derives_binary_name_and_env_prefix() {
        assert_eq!(derive_binary_name("Acme Corp"), "acme-corp-mcp");
        assert_eq!(derive_binary_name("acme-mcp"), "acme-mcp");
        assert_eq!(derive_binary_name("!!!"), "invok-mcp");
        assert_eq!(env_prefix(Some("a--b")), "A__B");
        assert_eq!(env_prefix(None), "PROVIDER");
    }

    #[test]
    fn builds_valid_bridge_bundle_and_rejects_file_or_oauth2() {
        let valid_provider = ExportApiProviderDto {
            id: 1,
            name: Some("Weather".to_string()),
            code: Some("open-meteo".to_string()),
            base_url: "https://api.open-meteo.com".to_string(),
            authentication_type: Some("BEARER_TOKEN".to_string()),
            api_key_location: Some("HEADER".to_string()),
            api_key_name: Some("Authorization".to_string()),
            api_key_value: Some("<YOUR_API_KEY>".to_string()),
            secondary_api_key_name: Some("X-Org".to_string()),
            secondary_api_key_value: Some("<YOUR_SECONDARY_KEY>".to_string()),
            secondary_api_key_location: Some("HEADER".to_string()),
            is_dynamic_auth: false,
            dynamic_auth_url: None,
            dynamic_auth_method: None,
            dynamic_auth_payload_type: None,
            dynamic_auth_payload_location: None,
            dynamic_auth_payload: None,
            dynamic_auth_token_extraction_path: None,
            dynamic_auth_invalidation_keywords: None,
            custom_headers: None,
            tools: vec![ExportApiToolDto {
                name: Some("Forecast".to_string()),
                code: Some("forecast".to_string()),
                description: Some("Get forecast".to_string()),
                endpoint_path: Some("/v1/forecast".to_string()),
                body_payload_template: None,
                http_method: Some("GET".to_string()),
                parameters: vec![ExportToolParameterDto {
                    name: Some("lat".to_string()),
                    param_type: Some("NUMBER".to_string()),
                    description: None,
                    required: Some(true),
                    default_value: None,
                }],
            }],
        };

        let bundle =
            build_bundle_from_providers(std::slice::from_ref(&valid_provider), Some("Acme Corp"))
                .expect("bundle builds");
        assert_eq!(bundle.binary_name, "acme-corp-mcp");
        assert_eq!(bundle.zip_filename, "acme-corp-mcp-server.zip");
        assert_eq!(&bundle.zip_bytes[0..4], b"PK\x03\x04");
        let zip_str = String::from_utf8_lossy(&bundle.zip_bytes);
        assert!(zip_str.contains("acme-corp-mcp/go.mod"));
        assert!(zip_str.contains("acme-corp-mcp/recipe.json"));
        assert!(zip_str.contains("OPEN_METEO_API_KEY="));
        assert!(zip_str.contains("OPEN_METEO_SECONDARY_API_KEY="));

        // Rejects FILE parameter
        let mut with_file = valid_provider.clone();
        with_file.tools[0].parameters[0].param_type = Some("FILE".to_string());
        assert!(build_bundle_from_providers(&[with_file], None).is_err());

        // Rejects OAuth2
        let mut with_oauth = valid_provider;
        with_oauth.authentication_type = Some("OAUTH2_AUTHORIZATION_CODE".to_string());
        assert!(build_bundle_from_providers(&[with_oauth], None).is_err());
    }
}
