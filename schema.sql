-- Invok Complete PostgreSQL Schema (Idempotent)

CREATE TABLE IF NOT EXISTS admin_credentials (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    username VARCHAR(255) NOT NULL UNIQUE,
    password_hash VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    failed_login_attempts INTEGER NOT NULL DEFAULT 0,
    first_login BOOLEAN NOT NULL DEFAULT TRUE,
    plan_type VARCHAR(255) NOT NULL DEFAULT 'FREE',
    monthly_executions_used INTEGER NOT NULL DEFAULT 0,
    usage_period_month VARCHAR(7),
    total_executions_used INTEGER NOT NULL DEFAULT 0,
    locked_until TIMESTAMPTZ,
    email VARCHAR(255) UNIQUE,
    email_verified BOOLEAN NOT NULL DEFAULT FALSE,
    email_verification_code VARCHAR(255),
    email_verification_expiry TIMESTAMPTZ,
    last_verification_sent_at TIMESTAMPTZ,
    password_reset_token VARCHAR(255) UNIQUE,
    password_reset_expiry TIMESTAMPTZ,
    session_id VARCHAR(255) UNIQUE,
    session_created_at TIMESTAMPTZ,
    session_expires_at TIMESTAMPTZ,
    allow_llm_import BOOLEAN NOT NULL DEFAULT FALSE
);

ALTER TABLE admin_credentials ADD COLUMN IF NOT EXISTS allow_llm_import BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE IF NOT EXISTS access_tokens (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    name VARCHAR(120) NOT NULL DEFAULT 'Principal (Admin)',
    description TEXT,
    encrypted_token TEXT NOT NULL,
    token_hash VARCHAR(64) UNIQUE,
    is_admin BOOLEAN NOT NULL DEFAULT FALSE,
    read_only BOOLEAN NOT NULL DEFAULT FALSE,
    allowed_tool_codes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS frontend_api_keys (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    name VARCHAR(100) NOT NULL,
    encrypted_key VARCHAR(255) NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS api_providers (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    name VARCHAR(255),
    base_url VARCHAR(255) NOT NULL,
    authentication_type VARCHAR(255),
    api_key_location VARCHAR(255),
    api_key_name VARCHAR(255),
    custom_headers_json TEXT,
    api_key_value TEXT,
    is_oauth2 BOOLEAN NOT NULL DEFAULT FALSE,
    oauth2_client_id VARCHAR(255),
    oauth2_client_secret TEXT,
    oauth2_authorization_url VARCHAR(255),
    oauth2_token_url VARCHAR(255),
    oauth2_scopes VARCHAR(255),
    oauth2_redirect_uri VARCHAR(255),
    oauth2_refresh_token TEXT,
    oauth2_access_token_expires_at TIMESTAMPTZ,
    oauth_preset_id VARCHAR(255),
    oauth_connection_config_json TEXT,
    is_dynamic_auth BOOLEAN NOT NULL DEFAULT FALSE,
    dynamic_auth_url VARCHAR(255),
    dynamic_auth_method VARCHAR(255),
    dynamic_auth_payload TEXT,
    dynamic_auth_payload_type VARCHAR(255),
    dynamic_auth_payload_location VARCHAR(255),
    dynamic_auth_token_extraction_path VARCHAR(255),
    dynamic_auth_invalidation_keywords TEXT,
    is_exportable BOOLEAN NOT NULL DEFAULT FALSE,
    secondary_api_key_name VARCHAR(255),
    secondary_api_key_value TEXT,
    secondary_api_key_location VARCHAR(255),
    CONSTRAINT uk_api_providers_code_tenant UNIQUE (code, tenant_id)
);

CREATE TABLE IF NOT EXISTS api_tools (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    name VARCHAR(255),
    description TEXT,
    provider_id BIGINT NOT NULL REFERENCES api_providers(id) ON DELETE CASCADE,
    endpoint_path VARCHAR(255),
    http_method VARCHAR(255),
    last_health_check TIMESTAMPTZ,
    healthy BOOLEAN NOT NULL DEFAULT TRUE,
    body_payload_template TEXT,
    is_exportable BOOLEAN NOT NULL DEFAULT FALSE,
    CONSTRAINT uk_api_tools_code_tenant UNIQUE (code, tenant_id)
);

CREATE TABLE IF NOT EXISTS tool_parameters (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    name VARCHAR(255),
    type VARCHAR(255),
    description TEXT,
    required BOOLEAN,
    default_value TEXT,
    api_tool_id BIGINT REFERENCES api_tools(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS tool_execution_logs (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    api_tool_id BIGINT REFERENCES api_tools(id) ON DELETE SET NULL,
    tool_code VARCHAR(255),
    tool_name VARCHAR(255),
    session_id TEXT,
    request_payload TEXT,
    response_payload TEXT,
    execution_time_ms BIGINT,
    success BOOLEAN NOT NULL DEFAULT FALSE,
    error_message TEXT,
    system_tool_name VARCHAR(255),
    toon_response_payload TEXT,
    raw_response_size INTEGER,
    toon_response_size INTEGER,
    executed_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS intent_memories (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    agent_id VARCHAR(255) NOT NULL,
    session_id VARCHAR(255),
    intent VARCHAR(2000) NOT NULL,
    verified TEXT,
    confidence DOUBLE PRECISION NOT NULL,
    boundary_hit VARCHAR(2000),
    tags TEXT,
    completed BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE IF NOT EXISTS knowledge_memories (
    id BIGSERIAL PRIMARY KEY,
    tenant_id VARCHAR(255) NOT NULL,
    code VARCHAR(255),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    title VARCHAR(255) NOT NULL,
    category VARCHAR(50) NOT NULL,
    content_what TEXT,
    content_why TEXT,
    content_where TEXT,
    content_learned TEXT
);

-- Indexes for tenant isolation and common query paths
CREATE INDEX IF NOT EXISTS idx_admin_credentials_tenant_id ON admin_credentials(tenant_id);
CREATE INDEX IF NOT EXISTS idx_admin_credentials_plan_created ON admin_credentials(plan_type, created_at);
CREATE INDEX IF NOT EXISTS idx_access_tokens_tenant_id ON access_tokens(tenant_id);
CREATE INDEX IF NOT EXISTS idx_access_tokens_token_hash ON access_tokens(token_hash);
CREATE INDEX IF NOT EXISTS idx_frontend_api_keys_tenant_id ON frontend_api_keys(tenant_id);
CREATE INDEX IF NOT EXISTS idx_api_providers_tenant_id ON api_providers(tenant_id);
CREATE INDEX IF NOT EXISTS idx_api_tools_tenant_id ON api_tools(tenant_id);
CREATE INDEX IF NOT EXISTS idx_api_tools_provider_id ON api_tools(provider_id);
CREATE INDEX IF NOT EXISTS idx_tool_parameters_api_tool_id ON tool_parameters(api_tool_id);
CREATE INDEX IF NOT EXISTS idx_tool_parameters_tenant_id ON tool_parameters(tenant_id);
CREATE INDEX IF NOT EXISTS idx_tool_execution_logs_tenant_executed_at ON tool_execution_logs(tenant_id, executed_at DESC);
CREATE INDEX IF NOT EXISTS idx_tool_execution_logs_api_tool_id ON tool_execution_logs(api_tool_id);
CREATE INDEX IF NOT EXISTS idx_intent_memories_tenant_id ON intent_memories(tenant_id);
CREATE INDEX IF NOT EXISTS idx_knowledge_memories_tenant_id ON knowledge_memories(tenant_id);
