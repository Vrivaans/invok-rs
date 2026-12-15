use std::env;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Environment {
    Local,
    Dev,
    Prod,
}

impl Environment {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "prod" | "production" => Self::Prod,
            "dev" | "development" => Self::Dev,
            _ => Self::Local,
        }
    }

    pub fn is_prod(&self) -> bool {
        matches!(self, Self::Prod)
    }

    pub fn is_local_or_dev(&self) -> bool {
        matches!(self, Self::Local | Self::Dev)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Dev => "dev",
            Self::Prod => "prod",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CookieSecureMode {
    Auto,
    True,
    False,
}

impl CookieSecureMode {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "true" => Self::True,
            "false" => Self::False,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientIpMode {
    Auto,
    Cloudflare,
    Direct,
}

impl ClientIpMode {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "cloudflare" => Self::Cloudflare,
            "direct" => Self::Direct,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub env: Environment,
    pub host: String,
    pub port: u16,
    pub base_url: String,
    pub log_format: String,
    pub static_dir: Option<String>,

    pub database_url: String,
    pub db_max_connections: u32,
    pub db_min_connections: u32,

    pub encryption_key: String,

    pub ssrf_allow_private_networks: bool,
    pub ssrf_allowed_hosts: Vec<String>,
    pub csrf_origin_validation: bool,
    pub allowed_origins: Vec<String>,
    pub client_ip_mode: ClientIpMode,
    pub http_connect_timeout: Duration,
    pub http_read_timeout: Duration,

    pub cookie_secure: CookieSecureMode,
    pub require_email_verification: bool,
    pub session_timeout_minutes: i64,
    pub session_max_lifetime_hours: i64,
    pub auth_max_failed_attempts: i32,
    pub auth_lockout_duration_minutes: i64,
    pub unverified_account_window_hours: i64,
    pub email_verification_code_ttl_hours: i64,
    pub allowed_email_domains: Vec<String>,

    pub local_bootstrap_enabled: bool,
    pub local_bootstrap_username: String,
    pub local_bootstrap_password: String,
    pub local_bootstrap_email: String,

    pub mcp_validate_origin: bool,
    pub mcp_server_name: String,
    pub mcp_version: String,
    pub memory_tools_enabled: bool,

    pub resend_api_key: String,
    pub resend_from: String,

    pub quota_free_max_providers: i64,
    pub quota_free_max_tools: i64,
    pub quota_free_max_monthly_executions: i32,
    pub quota_test_max_providers: i64,
    pub quota_test_max_tools: i64,
    pub quota_test_max_total_executions: i32,

    pub sandbox_ttl_hours: i64,
    pub sandbox_max_active_tenants: i64,
    pub sandbox_rate_limit_max_per_ip: usize,
    pub sandbox_rate_limit_window_hours: i64,
    pub register_rate_limit_max_per_ip: usize,
    pub register_rate_limit_window_hours: i64,
    pub analytics_retention_days: i64,
}

const DEFAULT_EMAIL_DOMAINS: &str = "gmail.com,googlemail.com,yahoo.com,yahoo.es,yahoo.com.ar,outlook.com,outlook.es,hotmail.com,hotmail.es,live.com,icloud.com,protonmail.com,proton.me,me.com,msn.com,fastmail.com,zoho.com,aol.com";

impl AppConfig {
    pub fn from_env() -> Self {
        let env_str = env_or("INVOK_ENV", "local");
        let env = Environment::from_str_lossy(&env_str);

        let ssrf_default = env.is_local_or_dev();
        let req_email_default = env.is_prod();
        let bootstrap_default = env.is_local_or_dev();

        let default_domains = if env.is_local_or_dev() {
            format!("{DEFAULT_EMAIL_DOMAINS},invok.local")
        } else {
            DEFAULT_EMAIL_DOMAINS.to_string()
        };

        let require_email_verification = if env.is_prod() {
            true
        } else {
            env_bool("INVOK_REQUIRE_EMAIL_VERIFICATION", req_email_default)
        };

        Self {
            host: env_or("INVOK_HOST", "0.0.0.0"),
            port: env_parse("INVOK_PORT", 8080),
            base_url: env_or("INVOK_BASE_URL", "http://localhost:8080"),
            log_format: env_or("INVOK_LOG_FORMAT", "pretty"),
            static_dir: detect_static_dir(),

            database_url: env_or(
                "DATABASE_URL",
                "postgres://postgres:postgres@localhost:5432/invok",
            ),
            db_max_connections: env_parse("INVOK_DB_MAX_CONNECTIONS", 20),
            db_min_connections: env_parse("INVOK_DB_MIN_CONNECTIONS", 5),

            encryption_key: env_or("INVOK_ENCRYPTION_KEY", "invok-secret-key"),

            ssrf_allow_private_networks: env_bool(
                "INVOK_SSRF_ALLOW_PRIVATE_NETWORKS",
                ssrf_default,
            ),
            ssrf_allowed_hosts: env_csv("INVOK_SSRF_ALLOWED_HOSTS"),
            csrf_origin_validation: env_bool("INVOK_CSRF_ORIGIN_VALIDATION", true),
            allowed_origins: env_csv("INVOK_ALLOWED_ORIGINS"),
            client_ip_mode: ClientIpMode::from_str_lossy(&env_or("INVOK_CLIENT_IP_MODE", "auto")),
            http_connect_timeout: Duration::from_secs(env_parse(
                "INVOK_HTTP_CONNECT_TIMEOUT_SECS",
                10,
            )),
            http_read_timeout: Duration::from_secs(env_parse("INVOK_HTTP_READ_TIMEOUT_SECS", 120)),

            cookie_secure: if env.is_prod() {
                CookieSecureMode::True
            } else {
                CookieSecureMode::from_str_lossy(&env_or("INVOK_COOKIE_SECURE", "auto"))
            },
            require_email_verification,
            session_timeout_minutes: env_parse("INVOK_SESSION_TIMEOUT_MINUTES", 300),
            session_max_lifetime_hours: env_parse("INVOK_SESSION_MAX_LIFETIME_HOURS", 168),
            auth_max_failed_attempts: env_parse("INVOK_AUTH_MAX_FAILED_ATTEMPTS", 5),
            auth_lockout_duration_minutes: env_parse("INVOK_AUTH_LOCKOUT_DURATION_MINUTES", 5),
            unverified_account_window_hours: env_parse("INVOK_UNVERIFIED_ACCOUNT_WINDOW_HOURS", 24),
            email_verification_code_ttl_hours: env_parse(
                "INVOK_EMAIL_VERIFICATION_CODE_TTL_HOURS",
                24,
            ),
            allowed_email_domains: env_or("INVOK_EMAIL_ALLOWED_DOMAINS", &default_domains)
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect(),

            local_bootstrap_enabled: env_bool("INVOK_LOCAL_BOOTSTRAP_ENABLED", bootstrap_default),
            local_bootstrap_username: env_or("INVOK_LOCAL_BOOTSTRAP_USERNAME", "admin"),
            local_bootstrap_password: env_or("INVOK_LOCAL_BOOTSTRAP_PASSWORD", "admin1234"),
            local_bootstrap_email: env_or("INVOK_LOCAL_BOOTSTRAP_EMAIL", "admin@invok.local"),

            mcp_validate_origin: env_bool("INVOK_MCP_VALIDATE_ORIGIN", true),
            mcp_server_name: env_or("INVOK_MCP_SERVER_NAME", "Invok"),
            mcp_version: env_or("INVOK_MCP_VERSION", "0.1.0"),
            memory_tools_enabled: env_bool("INVOK_MEMORY_TOOLS_ENABLED", false),

            resend_api_key: env_or("RESEND_API_KEY", ""),
            resend_from: env_or("RESEND_FROM", "Invok <onboarding@resend.dev>"),

            quota_free_max_providers: env_parse("INVOK_QUOTA_FREE_MAX_PROVIDERS", 0),
            quota_free_max_tools: env_parse("INVOK_QUOTA_FREE_MAX_TOOLS", 0),
            quota_free_max_monthly_executions: env_parse(
                "INVOK_QUOTA_FREE_MAX_MONTHLY_EXECUTIONS",
                0,
            ),
            quota_test_max_providers: env_parse("INVOK_QUOTA_TEST_MAX_PROVIDERS", 2),
            quota_test_max_tools: env_parse("INVOK_QUOTA_TEST_MAX_TOOLS", 5),
            quota_test_max_total_executions: env_parse("INVOK_QUOTA_TEST_MAX_TOTAL_EXECUTIONS", 50),

            sandbox_ttl_hours: env_parse("INVOK_SANDBOX_TTL_HOURS", 48),
            sandbox_max_active_tenants: env_parse("INVOK_SANDBOX_MAX_ACTIVE_TENANTS", 150),
            sandbox_rate_limit_max_per_ip: env_parse("INVOK_SANDBOX_RATE_LIMIT_MAX_PER_IP", 3),
            sandbox_rate_limit_window_hours: env_parse("INVOK_SANDBOX_RATE_LIMIT_WINDOW_HOURS", 24),
            register_rate_limit_max_per_ip: env_parse("INVOK_REGISTER_RATE_LIMIT_MAX_PER_IP", 5),
            register_rate_limit_window_hours: env_parse(
                "INVOK_REGISTER_RATE_LIMIT_WINDOW_HOURS",
                24,
            ),
            analytics_retention_days: env_parse("INVOK_ANALYTICS_RETENTION_DAYS", 0),
            env,
        }
    }
}

fn detect_static_dir() -> Option<String> {
    if let Ok(explicit) = env::var("INVOK_STATIC_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    for candidate in ["./static/browser", "../src/main/resources/static/browser"] {
        if std::path::Path::new(candidate).is_dir() {
            return Some(candidate.to_string());
        }
    }
    None
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> T {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<T>().ok())
        .unwrap_or(default)
}

fn env_bool(key: &str, default: bool) -> bool {
    env::var(key)
        .ok()
        .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        })
        .unwrap_or(default)
}

fn env_csv(key: &str) -> Vec<String> {
    env::var(key)
        .ok()
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
