# Invok Rust (`invok-rs`) Agent Contribution Guide

This directory contains the **Rust (Tokio + Axum + SQLx + Reqwest)** implementation of the **Invok** dynamic API-to-MCP gateway.

## Tech Stack (Locked)
- **Async Runtime**: `tokio` (no Actix)
- **Web Framework**: `axum` 0.8 + `tower` / `tower-http`
  - **CRITICAL**: Axum 0.8 route syntax is `/{id}` and `/{*path}` (NOT `/:id` or `/*path`).
- **Database**: PostgreSQL via `sqlx` 0.8 (runtime `sqlx::query` / `sqlx::query_as` queries — do NOT use compile-time `sqlx::query!` macros so builds/tests work without a live DB).
- **HTTP Client**: `reqwest` 0.12 (`rustls-tls`, `redirect::Policy::none()`, custom `SsrfSafeResolver`).
- **Crypto**: `aes-gcm` (`v3:` AES-256-GCM with HKDF-SHA256), `bcrypt`, `sha2`.
- **Logging**: `tracing` + `tracing-subscriber` (`pretty` or `json` via `INVOK_LOG_FORMAT`).

## Mandatory Invariants
1. **Strict Tenant Isolation**: SQLx has no Hibernate `@TenantId` auto-filtering. Every `SELECT`, `UPDATE`, and `DELETE` on tenant-scoped tables (`access_tokens`, `frontend_api_keys`, `api_providers`, `api_tools`, `tool_parameters`, `tool_execution_logs`, `intent_memories`, `knowledge_memories`) **MUST** include `WHERE tenant_id = $...`, and every `INSERT` **MUST** bind `tenant_id`.
2. **Zero Legacy Branding Policy**: Never introduce legacy brand names in code, comments, headers, cookies, env vars, or tests. Always use `Invok` / `INVOK_*` / `X-Invok-Token` / `ivk_`.
3. **Contract Parity**:
   - Controller errors (`AppError`) serialize as `ErrorMessage { message, details, stackTrace, status }`.
   - Middleware & `/admin/auth/*` errors serialize as `{"error": "...", "message": "..."}` (or `{"error": "..."}`).
   - `ApiToolResponse` & `ToolParameterResponse` omit `null` fields; `ApiProviderResponse`, `AuthStatusResponse`, `TokenStatusResponse`, `AccessTokenResponse`, `ToolTestResponse` keep `null` fields.
   - `serde_json` uses `preserve_order` so `ToonSerializer` preserves object key insertion order.
4. **SSRF & Secret Safety**:
   - All outbound HTTP calls must go through the SSRF-guarded `reqwest::Client` (`Policy::none()`, `SsrfSafeResolver`).
   - Never log raw API keys, tokens, or passwords; wrap payloads with `LogObfuscator`.
5. **Strict Auth Boundaries & Admin-Only LLM Import**:
   - `/admin/*`, `/api/keys*`, `/api/import*`, `/api/export/*` require `INVOK_SESSION` only (never `X-Invok-Token`).
   - `/api/v1/*`, `POST /mcp`, and `POST /mcp/tools/call` require `X-Invok-Token` only (never the frontend `INVOK_API_KEY` cookie). `GET /mcp/tools/list` is the only endpoint accepting the dynamic `INVOK_API_KEY` cookie for the UI badge.
   - `invok_import_recipe` must remain fail-closed (`allow_llm_import = FALSE` by default in `admin_credentials`) and restricted strictly to Admin tokens (`scope.admin == true`) even when enabled via `PUT /admin/token/llm-import`.
6. **Verification Gate**: Before finishing any change, run inside `invok-rs/`:
   - `cargo fmt --check`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo test` (includes `tests/property_tests.rs` `proptest` suites)
   - `cargo kani` (when touching `src/security_policy.rs` or `src/util/ssrf.rs`)
   - Verify zero legacy brand strings in `src/`, `tests/`, `Cargo.toml`, `schema.sql`, `.env.example`, `AGENTS.md`, `GOAL.md`, `README.md`, `README.es.md`, `.github/workflows/ci.yml`
