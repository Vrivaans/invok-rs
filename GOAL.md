# Invok Rust (`invok-rs`) Migration Goal Tracker

Migration of the **Invok** backend from Java/Spring Boot to **Rust (Tokio + Axum + SQLx + Reqwest)** inside `invok-rs/`.
Java sources outside `invok-rs/` remain untouched.

## Scope & Decisions
- **Phases 0–3 + Phase 5** implemented and verified (Foundation, Auth/Multi-tenancy/Tokens/Quotas, Providers/Tools/Recipes/Execution, MCP JSON-RPC 2.0 & Discovery, Analytics + Log Retention, Import + OpenAPI JSON/YAML + `invok_import_recipe`, Export JSON + Standalone Go MCP Bridge ZIP + n8n Direct Workflow Export, SPA static serving, Multi-stage `Dockerfile`).
- **Intentionally omitted**: Phase 4 (OAuth2 Authorization Code / Presets) and Tasks (`task_memory` / `invok_*_task` / `/tasks`).
- **Zero legacy branding policy**: All headers (`X-Invok-Token`), cookies (`INVOK_SESSION`, `INVOK_API_KEY`), prefixes (`ivk_`), env vars (`INVOK_*`), DB defaults (`invok`), and docs use **Invok** exclusively.
- **Fresh DB + single `schema.sql`**: Complete idempotent 9-table schema applied at startup (no incremental migration scripts).
- **Encryption**: AES-256-GCM (`v3:<base64>`) with HKDF-SHA256 derived key from `INVOK_ENCRYPTION_KEY`.
- **Observability**: `X-Request-Id` propagation, structured `tracing` spans (`pretty` or `json`), execution telemetry logs, `/healthz` and `/readyz`.

---

## Phase Checklist

### Phase 0: Workspace Scaffold, Schema, Config, Crypto & Core Utils
- [x] `invok-rs/GOAL.md` & `invok-rs/AGENTS.md`
- [x] `invok-rs/Cargo.toml` & `invok-rs/.env.example`
- [x] `invok-rs/schema.sql` (complete 9-table PostgreSQL DDL)
- [x] `src/config.rs` (`AppConfig`, `local`/`dev`/`prod` profiles, `INVOK_*` env vars)
- [x] `src/error.rs` (`AppError` -> `ErrorMessage` & `AuthError` -> `{"error","message"}`)
- [x] `src/crypto.rs` (AES-256-GCM `v3:`, HKDF-SHA256, BCrypt, SHA-256 hex & Base64, prod key guard)
- [x] `src/db/` (all 9 models, 9 enums, `schema.sql` init, `LocalDevBootstrap`)
- [x] `src/util/` (`client_ip`, `csv`, `egress_scrubber`, `log_obfuscator`, `sanitizer`, `ssrf`, `template`, `toon`, `yaml_parser`, `zip_writer`)
- [x] `src/routes/health.rs` (`GET /healthz`, `GET /readyz`)
- [x] Phase 0 unit tests passing (`cargo test --offline`)

### Phase 1: Auth, Multi-Tenancy, Middlewares, Setup, Tokens, Frontend Keys, Quotas & Sandbox
- [x] `src/middleware/` (`context`, `request_id`, `csrf`, `mcp_origin`, `admin_session`, `token_auth`)
- [x] `src/services/rate_limiter.rs` (`IpRateLimiterService`)
- [x] `src/services/quota.rs` (`QuotaService` with atomic SQL updates)
- [x] `src/services/email.rs` (`ResendEmailService`)
- [x] `src/services/access_token.rs` (`AccessTokenService`)
- [x] `src/services/frontend_key.rs` (`FrontendApiKeyService`)
- [x] `src/services/sandbox.rs` (`SandboxService` seeding & cleanup)
- [x] `src/services/auth.rs` (`AdminAuthService`)
- [x] `src/routes/` (`auth.rs` 11 endpoints, `setup.rs` 2 endpoints, `tokens.rs` 7 endpoints, `frontend_keys.rs` 3 endpoints)
- [x] Phase 1 unit & router guard tests passing (`cargo test --offline`)

### Phase 2: Providers, Tools, Recipes, Caching, Dynamic Auth & Tool Execution Engine
- [x] `src/services/log_batch.rs` (`LogBatchProcessor` async mpsc + 2s flush + shutdown drain)
- [x] `src/services/tool_cache.rs` (`ToolCacheManager` via `DashMap`)
- [x] `src/services/provider.rs` (`ApiProviderService`)
- [x] `src/services/tool.rs` (`ApiToolService` + batch tx + health check)
- [x] `src/services/dynamic_token.rs` (`DynamicTokenManager` 300s cache + GET/POST + extraction)
- [x] `src/services/memory.rs` (`MemoryService` for native `invok_*` intent/knowledge tools)
- [x] `src/services/execution.rs` (`ToolExecutionService` + `test_api_tool` + 401/keyword retry)
- [x] `src/services/openapi.rs` (`OpenApiService` 3.0.1 generator)
- [x] `src/routes/` (`providers.rs` 6 routes, `tools.rs` 10 routes, `recipes.rs` 2 routes)
- [x] Phase 2 unit + `wiremock` integration tests passing (`cargo test --offline`)

### Phase 3: MCP Core (Streamable HTTP JSON-RPC 2.0 + Legacy MCP + Tool Discovery)
- [x] `src/services/discovery.rs` (`ToolDiscoveryService` + built-in `invok_*` meta-tools)
- [x] `src/services/mcp_rpc.rs` (`McpRpcHandlerService` + protocol negotiation + error mapping)
- [x] `src/routes/mcp.rs` (`POST/GET/DELETE /mcp`, `GET /mcp/tools/list`, `POST /mcp/tools/call`)
- [x] `src/routes/mod.rs`, `src/state.rs`, `src/lib.rs`, `src/main.rs`
- [x] Phase 3 unit & router integration tests passing (`cargo test --offline`)

### Phase 5: Analytics, Import/OpenAPI, Export/Go-Bridge/n8n, Docs, SPA & Docker
- [x] `src/services/guide.rs` & `src/routes/public_guide.rs` (`GET /public/invok/guide/v1`, `/public/invok/guide`)
- [x] `src/routes/spa.rs` (serves `invok-rs/static/browser` Angular bundle)
- [x] `src/services/analytics.rs` & `src/routes/analytics.rs` (`summary`, `logs`, `logs/export` CSV, `DELETE logs`, retention job)
- [x] `src/services/openapi_parser.rs`, `src/services/import.rs`, `src/routes/import.rs` (`POST /api/import*` + `invok_import_recipe`)
- [x] `src/services/export.rs`, `src/services/mcp_bridge_export.rs`, `src/services/n8n_export.rs`, `src/routes/export.rs` (`/api/export/providers`, `/api/export/mcp-bridge`, `/api/export/n8n-workflow`)
- [x] `invok-rs/Dockerfile` & `invok-rs/.dockerignore`

### Final Verification
- [x] `cargo fmt --check`
- [x] `cargo clippy --offline --all-targets -- -D warnings`
- [x] `cargo test --offline`
- [x] Zero legacy brand references in `invok-rs/` source, config, schema, Dockerfile, and docs
- [x] Live end-to-end QA against PostgreSQL and real public APIs
