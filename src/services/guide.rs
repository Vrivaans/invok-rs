use serde_json::{json, Value};

pub fn build_guide(api_name: Option<&str>, goal: Option<&str>, lang: &str) -> Value {
    let english = lang.trim().eq_ignore_ascii_case("en");
    let target_api = api_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("<API_NAME>");
    let target_goal = goal
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if english {
            "Define provider and tools compatible with Invok"
        } else {
            "Definir provider y tools compatibles con Invok"
        });

    let provider_template = json!({
        "name": "Provider Name",
        "code": "provider-code",
        "baseUrl": "https://api.example.com",
        "authenticationType": "NONE",
        "apiKeyLocation": "NONE",
        "apiKeyName": "",
        "apiKeyValue": "",
        "isDynamicAuth": false,
        "customHeaders": {
            "Accept": "application/json",
            "User-Agent": "Invok/1.0"
        },
        "tools": [{
            "name": "Tool Name",
            "code": "tool-code",
            "description": if english { "What this tool does" } else { "Que hace esta tool" },
            "endpointPath": "/v1/resource/{id}",
            "httpMethod": "GET",
            "enabled": true,
            "isExportable": true,
            "parameters": [
                {
                    "name": "id",
                    "type": "STRING",
                    "description": "Path param",
                    "required": true,
                    "defaultValue": ""
                },
                {
                    "name": "limit",
                    "type": "NUMBER",
                    "description": if english { "Max amount" } else { "Cantidad maxima" },
                    "required": false,
                    "defaultValue": "10"
                }
            ]
        }]
    });

    let core_rules = if english {
        vec![
            "The root JSON must be an array of providers.",
            "Each provider requires: name, code, baseUrl, authenticationType, apiKeyLocation, tools.",
            "Valid authenticationType values: NONE, API_KEY, BEARER_TOKEN, BASIC_AUTH.",
            "Valid apiKeyLocation values: NONE, HEADER, QUERY_PARAMETER, IN_BODY.",
            "Each tool requires: name, code, description, endpointPath, httpMethod, parameters.",
            "Valid httpMethod values: GET, POST, PUT, DELETE, PATCH, HEAD, OPTIONS, TRACE.",
            "Valid parameter types: STRING, NUMBER, BOOLEAN, OBJECT, ARRAY, FILE.",
            "For public endpoints without token use authenticationType=NONE and apiKeyLocation=NONE.",
            "If endpointPath uses {param}, that param must exist in parameters with the same name.",
            "For GET/DELETE, non-path params go to query string automatically.",
        ]
    } else {
        vec![
            "El JSON raiz debe ser un array de providers.",
            "Cada provider requiere: name, code, baseUrl, authenticationType, apiKeyLocation, tools.",
            "authenticationType validos: NONE, API_KEY, BEARER_TOKEN, BASIC_AUTH.",
            "apiKeyLocation validos: NONE, HEADER, QUERY_PARAMETER, IN_BODY.",
            "Cada tool requiere: name, code, description, endpointPath, httpMethod, parameters.",
            "httpMethod validos: GET, POST, PUT, DELETE, PATCH, HEAD, OPTIONS, TRACE.",
            "Tipos de parametros validos: STRING, NUMBER, BOOLEAN, OBJECT, ARRAY, FILE.",
            "Para endpoints publicos sin token usar authenticationType=NONE y apiKeyLocation=NONE.",
            "Si endpointPath usa {param}, ese parametro debe existir en parameters con el mismo nombre.",
            "En GET/DELETE los parametros no-path van por query string automaticamente.",
        ]
    };

    let advanced_cases = if english {
        json!({
            "dynamic_auth": [
                "Set isDynamicAuth=true.",
                "Fill dynamicAuthUrl, dynamicAuthMethod, dynamicAuthPayloadType, dynamicAuthPayloadLocation.",
                "Define dynamicAuthPayload with placeholders required by the external API.",
                "Define dynamicAuthTokenExtractionPath and dynamicAuthInvalidationKeywords."
            ],
            "secondary_auth": [
                "Configure secondaryApiKeyName, secondaryApiKeyValue and secondaryApiKeyLocation.",
                "Use when the API requires two credentials in header/query/body."
            ],
            "body_payload_template": [
                "Define bodyPayloadTemplate in the tool to control final JSON structure.",
                "Use placeholders {{param}} to interpolate values.",
                "Ensure required params exist in parameters."
            ]
        })
    } else {
        json!({
            "dynamic_auth": [
                "Setear isDynamicAuth=true.",
                "Completar dynamicAuthUrl, dynamicAuthMethod, dynamicAuthPayloadType, dynamicAuthPayloadLocation.",
                "Definir dynamicAuthPayload con placeholders requeridos por la API externa.",
                "Definir dynamicAuthTokenExtractionPath y dynamicAuthInvalidationKeywords."
            ],
            "secondary_auth": [
                "Configurar secondaryApiKeyName, secondaryApiKeyValue y secondaryApiKeyLocation.",
                "Usar cuando la API exige dos credenciales en header/query/body."
            ],
            "body_payload_template": [
                "Definir bodyPayloadTemplate en la tool para controlar estructura final del JSON.",
                "Usar placeholders {{param}} para interpolar valores.",
                "Asegurar que los parametros requeridos existan en parameters."
            ]
        })
    };

    let recommended_flow = if english {
        vec![
            "1) Confirm official baseUrl and stable API endpoints.",
            "2) Pick 2-5 simple useful tools (ideal for demo).",
            "3) Define the right auth (including dynamic/secondary when needed).",
            "4) Define minimal parameters with sensible defaults.",
            "5) Use bodyPayloadTemplate when body requires fixed structure.",
            "6) Validate enums and field names exactly.",
        ]
    } else {
        vec![
            "1) Confirmar baseUrl oficial y endpoints estables de la API.",
            "2) Elegir 2-5 tools simples y utiles (ideal para demo).",
            "3) Definir autenticacion correcta (incluyendo dynamic/secondary si aplica).",
            "4) Definir parametros minimos con defaults razonables.",
            "5) Usar bodyPayloadTemplate cuando el body requiera estructura fija.",
            "6) Validar que los enums y nombres de campos sean exactos.",
        ]
    };

    let validation_checklist = if english {
        vec![
            "The JSON parses correctly.",
            "All enums are valid and uppercase where required.",
            "No unknown fields outside Invok import/export format.",
            "Each tool has a unique code inside the provider.",
            "required=true fields are actually mandatory in external API.",
            "Defaults do not force empty queries that break endpoints.",
        ]
    } else {
        vec![
            "El JSON parsea correctamente.",
            "Todos los enums son validos y en mayusculas donde corresponde.",
            "No hay fields desconocidos fuera del formato export/import de Invok.",
            "Cada tool tiene code unico dentro del provider.",
            "Los required=true son realmente obligatorios en la API externa.",
            "Los defaults no fuerzan queries vacias que rompan el endpoint.",
        ]
    };

    let example_prompt = if english {
        format!(
            "I want to integrate {target_api} for {target_goal}. Generate an Invok-import-ready JSON following this guide."
        )
    } else {
        format!(
            "Quiero integrar {target_api} para {target_goal}. Genera un JSON listo para importar en Invok siguiendo esta guia."
        )
    };

    json!({
        "tool": "invok_guide",
        "version": "1.1",
        "language": if english { "en" } else { "es" },
        "purpose": if english {
            "Unified guide for humans and agents: build Invok-compatible integration JSON."
        } else {
            "Guia unificada para humanos y agentes: crear integrations JSON compatibles con Invok."
        },
        "public_docs_endpoint": "/public/invok/guide/v1",
        "agent_tool_available": {
            "name": "invok_guide",
            "import_tool": "invok_import_recipe",
            "import_tool_enabled_by_default": false,
            "how_to_use": if english {
                "Invoke invok_guide with optional api_name and goal, then give the generated JSON array to the admin user to import manually in the Invok UI. invok_import_recipe is disabled by default and only works for Admin tokens if explicitly enabled in Invok Token settings."
            } else {
                "Invocar invok_guide con api_name y goal opcionales y entregar el array JSON generado al administrador para importarlo manualmente desde la UI de Invok. invok_import_recipe esta desactivada por defecto y solo funciona para tokens Admin si el administrador la habilita en Invok Token."
            }
        },
        "input_received": {
            "api_name": target_api,
            "goal": target_goal
        },
        "supported_patterns": [
            "public_no_auth",
            "api_key_header_query_body",
            "bearer_token",
            "basic_auth",
            "dynamic_auth",
            "secondary_auth",
            "body_payload_template"
        ],
        "core_rules": core_rules,
        "advanced_cases": advanced_cases,
        "recommended_authoring_flow": recommended_flow,
        "provider_template": provider_template,
        "validation_checklist": validation_checklist,
        "example_prompt": example_prompt
    })
}
