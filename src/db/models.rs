use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlanType {
    Test,
    Free,
    Pro,
    Enterprise,
}

impl PlanType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Test => "TEST",
            Self::Free => "FREE",
            Self::Pro => "PRO",
            Self::Enterprise => "ENTERPRISE",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "TEST" => Self::Test,
            "PRO" => Self::Pro,
            "ENTERPRISE" => Self::Enterprise,
            _ => Self::Free,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ApiKeyLocation {
    None,
    Header,
    QueryParameter,
    InBody,
}

impl ApiKeyLocation {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Header => "HEADER",
            Self::QueryParameter => "QUERY_PARAMETER",
            Self::InBody => "IN_BODY",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "NONE" => Some(Self::None),
            "HEADER" => Some(Self::Header),
            "QUERY_PARAMETER" => Some(Self::QueryParameter),
            "IN_BODY" => Some(Self::InBody),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthenticationType {
    None,
    ApiKey,
    BearerToken,
    BasicAuth,
    Oauth2AuthorizationCode,
}

impl AuthenticationType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::ApiKey => "API_KEY",
            Self::BearerToken => "BEARER_TOKEN",
            Self::BasicAuth => "BASIC_AUTH",
            Self::Oauth2AuthorizationCode => "OAUTH2_AUTHORIZATION_CODE",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "NONE" => Some(Self::None),
            "API_KEY" => Some(Self::ApiKey),
            "BEARER_TOKEN" => Some(Self::BearerToken),
            "BASIC_AUTH" => Some(Self::BasicAuth),
            "OAUTH2_AUTHORIZATION_CODE" => Some(Self::Oauth2AuthorizationCode),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DynamicAuthMethod {
    Get,
    Post,
}

impl DynamicAuthMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "GET" => Some(Self::Get),
            "POST" => Some(Self::Post),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DynamicAuthPayloadLocation {
    Body,
    QueryParameters,
    Headers,
}

impl DynamicAuthPayloadLocation {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Body => "BODY",
            Self::QueryParameters => "QUERY_PARAMETERS",
            Self::Headers => "HEADERS",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "BODY" => Some(Self::Body),
            "QUERY_PARAMETERS" => Some(Self::QueryParameters),
            "HEADERS" => Some(Self::Headers),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DynamicAuthPayloadType {
    Json,
    FormData,
}

impl DynamicAuthPayloadType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::FormData => "FORM_DATA",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "JSON" => Some(Self::Json),
            "FORM_DATA" => Some(Self::FormData),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
    Patch,
    Head,
    Options,
    Trace,
}

impl HttpMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
            Self::Patch => "PATCH",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
            Self::Trace => "TRACE",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "GET" => Some(Self::Get),
            "POST" => Some(Self::Post),
            "PUT" => Some(Self::Put),
            "DELETE" => Some(Self::Delete),
            "PATCH" => Some(Self::Patch),
            "HEAD" => Some(Self::Head),
            "OPTIONS" => Some(Self::Options),
            "TRACE" => Some(Self::Trace),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ParameterType {
    String,
    Number,
    Boolean,
    Object,
    Array,
    File,
}

impl ParameterType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::String => "STRING",
            Self::Number => "NUMBER",
            Self::Boolean => "BOOLEAN",
            Self::Object => "OBJECT",
            Self::Array => "ARRAY",
            Self::File => "FILE",
        }
    }

    pub fn json_schema_type(&self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Object => "object",
            Self::Array => "array",
            Self::File => "file",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "STRING" => Some(Self::String),
            "NUMBER" => Some(Self::Number),
            "BOOLEAN" => Some(Self::Boolean),
            "OBJECT" => Some(Self::Object),
            "ARRAY" => Some(Self::Array),
            "FILE" => Some(Self::File),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum KnowledgeCategory {
    Architecture,
    Bugfix,
    Decision,
    Pattern,
    Learning,
    Discovery,
    Config,
    Manual,
}

impl KnowledgeCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Architecture => "ARCHITECTURE",
            Self::Bugfix => "BUGFIX",
            Self::Decision => "DECISION",
            Self::Pattern => "PATTERN",
            Self::Learning => "LEARNING",
            Self::Discovery => "DISCOVERY",
            Self::Config => "CONFIG",
            Self::Manual => "MANUAL",
        }
    }

    pub fn from_str_strict(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "ARCHITECTURE" => Some(Self::Architecture),
            "BUGFIX" => Some(Self::Bugfix),
            "DECISION" => Some(Self::Decision),
            "PATTERN" => Some(Self::Pattern),
            "LEARNING" => Some(Self::Learning),
            "DISCOVERY" => Some(Self::Discovery),
            "CONFIG" => Some(Self::Config),
            "MANUAL" => Some(Self::Manual),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct AdminCredential {
    pub id: i64,
    pub tenant_id: String,
    pub username: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
    pub failed_login_attempts: i32,
    pub first_login: bool,
    pub plan_type: String,
    pub monthly_executions_used: i32,
    pub usage_period_month: Option<String>,
    pub total_executions_used: i32,
    pub locked_until: Option<DateTime<Utc>>,
    pub email: Option<String>,
    pub email_verified: bool,
    pub email_verification_code: Option<String>,
    pub email_verification_expiry: Option<DateTime<Utc>>,
    pub last_verification_sent_at: Option<DateTime<Utc>>,
    pub password_reset_token: Option<String>,
    pub password_reset_expiry: Option<DateTime<Utc>>,
    pub session_id: Option<String>,
    pub session_created_at: Option<DateTime<Utc>>,
    pub session_expires_at: Option<DateTime<Utc>>,
    pub allow_llm_import: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct AccessToken {
    pub id: i64,
    pub tenant_id: String,
    pub name: String,
    pub description: Option<String>,
    pub encrypted_token: String,
    pub token_hash: Option<String>,
    pub is_admin: bool,
    pub read_only: bool,
    pub allowed_tool_codes: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct FrontendApiKey {
    pub id: i64,
    pub tenant_id: String,
    pub name: String,
    pub encrypted_key: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct ApiProvider {
    pub id: i64,
    pub tenant_id: String,
    pub code: Option<String>,
    pub enabled: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: Option<String>,
    pub base_url: String,
    pub authentication_type: Option<String>,
    pub api_key_location: Option<String>,
    pub api_key_name: Option<String>,
    pub custom_headers_json: Option<String>,
    pub api_key_value: Option<String>,
    pub is_oauth2: bool,
    pub oauth2_client_id: Option<String>,
    pub oauth2_client_secret: Option<String>,
    pub oauth2_authorization_url: Option<String>,
    pub oauth2_token_url: Option<String>,
    pub oauth2_scopes: Option<String>,
    pub oauth2_redirect_uri: Option<String>,
    pub oauth2_refresh_token: Option<String>,
    pub oauth2_access_token_expires_at: Option<DateTime<Utc>>,
    pub oauth_preset_id: Option<String>,
    pub oauth_connection_config_json: Option<String>,
    pub is_dynamic_auth: bool,
    pub dynamic_auth_url: Option<String>,
    pub dynamic_auth_method: Option<String>,
    pub dynamic_auth_payload: Option<String>,
    pub dynamic_auth_payload_type: Option<String>,
    pub dynamic_auth_payload_location: Option<String>,
    pub dynamic_auth_token_extraction_path: Option<String>,
    pub dynamic_auth_invalidation_keywords: Option<String>,
    pub is_exportable: bool,
    pub secondary_api_key_name: Option<String>,
    pub secondary_api_key_value: Option<String>,
    pub secondary_api_key_location: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct ApiTool {
    pub id: i64,
    pub tenant_id: String,
    pub code: Option<String>,
    pub enabled: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub provider_id: i64,
    pub endpoint_path: Option<String>,
    pub http_method: Option<String>,
    pub last_health_check: Option<DateTime<Utc>>,
    pub healthy: bool,
    pub body_payload_template: Option<String>,
    pub is_exportable: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct ToolParameter {
    pub id: i64,
    pub tenant_id: String,
    pub code: Option<String>,
    pub enabled: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: Option<String>,
    #[sqlx(rename = "type")]
    pub param_type: Option<String>,
    pub description: Option<String>,
    pub required: Option<bool>,
    pub default_value: Option<String>,
    pub api_tool_id: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct NewToolExecutionLog {
    pub tenant_id: String,
    pub api_tool_id: Option<i64>,
    pub tool_code: Option<String>,
    pub tool_name: Option<String>,
    pub session_id: Option<String>,
    pub request_payload: Option<String>,
    pub response_payload: Option<String>,
    pub execution_time_ms: i64,
    pub success: bool,
    pub error_message: Option<String>,
    pub system_tool_name: Option<String>,
    pub toon_response_payload: Option<String>,
    pub raw_response_size: Option<i32>,
    pub toon_response_size: Option<i32>,
    pub executed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct IntentMemory {
    pub id: i64,
    pub tenant_id: String,
    pub code: Option<String>,
    pub enabled: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub agent_id: String,
    pub session_id: Option<String>,
    pub intent: String,
    pub verified: Option<String>,
    pub confidence: f64,
    pub boundary_hit: Option<String>,
    pub tags: Option<String>,
    pub completed: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeMemory {
    pub id: i64,
    pub tenant_id: String,
    pub code: Option<String>,
    pub enabled: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub title: String,
    pub category: String,
    pub content_what: Option<String>,
    pub content_why: Option<String>,
    pub content_where: Option<String>,
    pub content_learned: Option<String>,
}
