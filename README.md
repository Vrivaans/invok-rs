English | [Español](README.es.md)

# Invok (`invok-rs`)

**Invok (`invok-rs`)** is the Rust (**Tokio + Axum + SQLx + Reqwest**) implementation of the **Invok** dynamic API-to-MCP gateway. It connects Model Context Protocol (MCP) clients, LLMs, and external workflow engines (such as n8n) to any REST API configured at runtime — without coding custom MCP plugins per integration.

---

## 1. Overview & Differences vs. the Legacy Java Edition

`invok-rs` was built to replace heavy JVM runtime overhead with a small, fast single binary designed for local setups, containers, and low-footprint VPS deployments:

- **Stack**: Rust (2021 edition), `tokio`, `axum` 0.8, `sqlx` 0.8 (PostgreSQL), `reqwest` 0.12 (`rustls-tls`), `aes-gcm`, `bcrypt`, `tracing`.
- **Footprint & Startup**: Sub-second startup and ~23–28 MB RSS observed in debug builds (smaller in `--release`).
- **Database Initialization**: Uses a single idempotent PostgreSQL schema ([`schema.sql`](schema.sql)) with 9 tables (`admin_credentials`, `access_tokens`, `frontend_api_keys`, `api_providers`, `api_tools`, `tool_parameters`, `tool_execution_logs`, `intent_memories`, `knowledge_memories`) automatically applied on startup — no Flyway migrations or Hibernate DDL.
- **Intentionally Omitted Features**:
  - **OAuth2 Authorization Code / OAuth Presets** (`API_KEY`, `BEARER_TOKEN`, `BASIC_AUTH`, and **Dynamic Auth** login-token refresh are fully supported).
  - **Tasks UI & Task Memory (`task_memory` / `invok_*_task`)**: removed so Invok stays focused purely as an API-to-MCP / REST bridge.
- **Security Hardening over the Legacy Edition**:
  - Strict separation between browser cookies and programmatic `X-Invok-Token` credentials on `/api/v1/*`.
  - Account-level, Admin-only opt-in gating for `invok_import_recipe` (disabled by default).

---

## 2. Architecture & Security Model

### Credential & Auth Boundaries

Invok enforces three isolated authentication layers to protect management actions and isolate LLM access from the browser UI:

| Credential | Scope / Endpoints | Intended Caller | Notes |
| --- | --- | --- | --- |
| `INVOK_SESSION` cookie | `/admin/*`, `/api/keys*`, `/api/import*`, `/api/export/*` | Human administrator (Browser UI) | Sliding idle timeout + absolute max lifetime; CSRF/Origin protected. Never accepts `X-Invok-Token`. |
| `INVOK_API_KEY` cookie (`ivk_*`) | `GET /mcp/tools/list` **only** | Browser UI connectivity indicator | Per-session dynamic key rotated by login/session. Rejected (`401`) on `POST /mcp` and `/api/v1/*`. |
| `X-Invok-Token` header (PAT) | `POST /mcp`, `POST /mcp/`, `POST /mcp/tools/call`, `/api/v1/*` | MCP harnesses, LLMs, n8n, scripts | Supports scoped non-admin tokens (`readOnly`, `allowedToolCodes`, expiration). |

### Token Scoping (Admin vs. Extra Users)

- **Admin Tokens (`admin: true`)**: Can invoke all enabled API tools for the tenant and native system tools (`invok_guide`, `invok_refresh_tool_cache`, and `invok_import_recipe` only when explicitly enabled at the account level).
- **Restricted / Extra User Tokens (`admin: false`)**:
  - Optional `readOnly: true` blocks all non-`GET` API tools (`POST`, `PUT`, `PATCH`, `DELETE`).
  - Optional `allowedToolCodes` allowlist restricts discovery (`tools/list`) and execution (`tools/call`, `/api/v1/execute/*`) to specific tool codes.
  - Optional expiration timestamp (`expiresAt`).
  - Never allowed to execute `invok_*` native system tools.

### `invok_import_recipe` Security Policy (Disabled by Default)

By design, external APIs and endpoints are added manually by a human administrator from the UI so a compromised or prompt-injected LLM cannot register malicious endpoints silently:

- **`allow_llm_import` defaults to `FALSE`** in `admin_credentials`.
- While disabled, `invok_import_recipe` is **hidden** from `tools/list` and **blocked** (`Permission denied`) in `tools/call`.
- An authenticated human admin can toggle it via **Invok Token → LLM Tool Import** (`GET` / `PUT /admin/token/llm-import`), only after acknowledging an explicit prompt-injection risk confirmation checkbox.
- Even when enabled for the account, **`invok_import_recipe` remains restricted strictly to Admin tokens** — restricted/extra user tokens can never see or run it.

### Defense-in-Depth Protections

- **Encrypted Secrets at Rest**: Provider API keys, secondary keys, and dynamic auth payloads are encrypted with AES-256-GCM (`v3:` prefix, HKDF-SHA256 key derivation).
- **SSRF Protection**: Outbound API requests use `reqwest` with `redirect::Policy::none()` and a custom DNS resolver (`SsrfSafeResolver`) blocking cloud metadata IPs (`169.254.169.254`) and private/loopback networks (when `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`).
- **CSRF / Origin Validation**: Validates `Origin`, `Referer`, and `Sec-Fetch-Site` on mutating admin/session requests and `POST /mcp` (`INVOK_MCP_VALIDATE_ORIGIN`).
- **Prompt Injection & Egress Controls**:
  - API responses are wrapped in `<UntrustedExternalContent>` and formatted with **TOON** (Token-Oriented Object Notation) to reduce token size.
  - Outbound parameters pass through `egress_scrubber`; execution logs pass through `LogObfuscator`.

---

## 3. Local Quick Start

### Prerequisites

- **Rust toolchain** (stable, matching `rust:1.93` or newer)
- **PostgreSQL 15+**
- **Node.js & Angular CLI** (only required if rebuilding the Angular frontend in `frontend/` into `static/`)

### Setup & Run

1. **Create the PostgreSQL database**:
   ```bash
   createdb -U postgres invok
   ```

2. **Configure environment variables** (from the `invok-rs` project root):
   ```bash
   cp .env.example .env
   ```
   Edit `DATABASE_URL` in `.env` if your PostgreSQL host, user, or password differs.

3. **Build the Angular UI** (if `static/browser` is not already built):
   ```bash
   cd frontend
   npm install
   npx ng build --output-path ../static
   cd ..
   ```

4. **Run the server**:
   ```bash
   cargo run
   # Or build an optimized binary:
   cargo build --release
   ./target/release/invok-rs
   ```

5. **Log in locally**:
   Open `http://localhost:8080`. With `INVOK_ENV=local` and `INVOK_LOCAL_BOOTSTRAP_ENABLED=true`, Invok automatically creates an initial `FREE` admin user if `admin_credentials` is empty:
   - **Username**: `admin`
   - **Password**: `admin1234`
   - **Email**: `admin@invok.local`

> Note: Local sandbox users (`POST /admin/auth/quick-test`) and `@invok.local` dev registrations auto-bypass email verification only when `INVOK_ENV=local` or `dev`.

---

## 4. Connecting MCP Clients & External Intermediaries

### MCP Streamable HTTP (Antigravity, Claude Desktop, Cursor, etc.)

Configure your MCP client with your tenant's `X-Invok-Token`:

```json
{
  "mcpServers": {
    "invok": {
      "type": "streamable-http",
      "url": "http://127.0.0.1:8080/mcp",
      "headers": {
        "X-Invok-Token": "PASTE_YOUR_RAW_INVOK_TOKEN"
      }
    }
  }
}
```

Legacy endpoints `GET /mcp/tools/list` and `POST /mcp/tools/call` are also available (`POST /mcp/tools/call` strictly requires `X-Invok-Token`).

### REST Gateway & n8n Intermediary

Use Invok as a secure, centralized REST proxy for n8n workflows, OpenAPI consumers, or scripts using `X-Invok-Token`:

- **OpenAPI 3.0.1 Spec**: `GET /api/v1/recipes/openapi.json` (with header `X-Invok-Token`)
- **Execute Tool**:
  ```bash
  curl -X POST http://127.0.0.1:8080/api/v1/execute/open_meteo_forecast \
    -H "Content-Type: application/json" \
    -H "X-Invok-Token: YOUR_RAW_TOKEN" \
    -d '{"latitude": -34.60, "longitude": -58.38, "current_weather": "true"}'
  ```

> Neither `/api/v1/recipes/openapi.json` nor `/api/v1/execute/{tool_code}` accepts the browser `INVOK_API_KEY` cookie.

### Built-In Importers & Exporters (`INVOK_SESSION` Only)

- **Import** (`POST /api/import`, `/api/import/`, `/api/import/providers`): accepts Invok JSON arrays and OpenAPI 3.x / Swagger 2.0 JSON or YAML specs.
- **Export**:
  - `GET /api/export/providers`: sanitized Invok JSON recipe (`<YOUR_API_KEY>` masked placeholders).
  - `GET /api/export/n8n-workflow`: ready-to-import n8n workflow JSON.
  - `GET /api/export/mcp-bridge?name=...`: standalone Go MCP stdio bridge source ZIP bundle.
- *(Quota rule: `TEST` sandbox accounts receive `403 Forbidden` on OpenAPI and export endpoints.)*

---

## 5. Native MCP Tools (`invok_*`)

Native tools are only visible to **Admin tokens** (`admin: true`):

| Tool Name | Default State | Purpose |
| --- | --- | --- |
| `invok_guide` | **Enabled** | Returns Invok recipe/setup guidance (`api_name`, `goal`, `lang`). |
| `invok_refresh_tool_cache` | **Enabled** | Refreshes the tenant's in-memory API tool cache from PostgreSQL. |
| `invok_import_recipe` | **Disabled (Opt-in)** | Imports an Invok JSON recipe or OpenAPI spec. Requires `allow_llm_import = TRUE` set by a human admin in UI **and** an Admin `X-Invok-Token`. |
| `invok_save_intent`, `invok_get_intent`, `invok_complete_intent`, `invok_delete_intent` | **Disabled** (`INVOK_MEMORY_TOOLS_ENABLED=false`) | Agent intent checkpointing stored in `intent_memories`. |
| `invok_save_knowledge`, `invok_search_knowledge`, `invok_delete_knowledge` | **Disabled** (`INVOK_MEMORY_TOOLS_ENABLED=false`) | Structured engineering/domain notes stored in `knowledge_memories`. |

---

## 6. Environment Variables Reference

All variables below correspond to [`.env.example`](.env.example):

### Core, Server & Database
| Variable | Default | Description |
| --- | --- | --- |
| `INVOK_ENV` | `local` | Environment mode (`local`, `dev`, `prod`). |
| `INVOK_HOST` / `INVOK_PORT` | `0.0.0.0` / `8080` | Bind address and HTTP port. |
| `INVOK_BASE_URL` | `http://localhost:8080` | Public base URL (used for CSRF origin trust and links). |
| `INVOK_LOG_FORMAT` | `pretty` | `pretty` or `json` (`RUST_LOG` controls verbosity). |
| `INVOK_STATIC_DIR` | *(auto-detected)* | Path to compiled Angular `browser/` directory (`./static/browser` or `../src/main/resources/static/browser`). |
| `DATABASE_URL` | `postgres://postgres:postgres@localhost:5432/invok` | PostgreSQL connection URI. |
| `INVOK_DB_MAX_CONNECTIONS` / `MIN` | `20` / `5` | SQLx pool sizing. |

### Security, Cryptography & Network
| Variable | Default | Description |
| --- | --- | --- |
| `INVOK_ENCRYPTION_KEY` | `invok-local-dev-key-change-in-prod` | Secret used to derive AES-256-GCM key. **Startup refuses default/weak keys (< 16 chars) when `INVOK_ENV=prod`.** |
| `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS` | `true` (set `false` in `prod`) | Allow/block RFC1918 & loopback upstream targets. Metadata IPs remain blocked regardless. |
| `INVOK_SSRF_ALLOWED_HOSTS` | *(empty)* | Comma-separated host allowlist overriding private-network block. |
| `INVOK_CSRF_ORIGIN_VALIDATION` | `true` | Enforce CSRF origin checks on mutating browser/API endpoints. |
| `INVOK_ALLOWED_ORIGINS` | *(empty)* | Extra trusted CORS/CSRF origins (comma-separated). |
| `INVOK_CLIENT_IP_MODE` | `auto` | Client IP extraction (`auto`, `direct`, `cloudflare`, etc.). |
| `INVOK_HTTP_CONNECT_TIMEOUT_SECS` / `READ` | `10` / `120` | Upstream HTTP request timeouts. |

### Auth, Sessions, MCP & Email
| Variable | Default | Description |
| --- | --- | --- |
| `INVOK_COOKIE_SECURE` | `auto` | `auto`, `true`, or `false` (`true` recommended behind HTTPS). |
| `INVOK_REQUIRE_EMAIL_VERIFICATION` | `false` | Require email verification before using UI/bridge in non-local envs. |
| `INVOK_SESSION_TIMEOUT_MINUTES` / `MAX_LIFETIME_HOURS` | `300` / `168` | Idle session timeout (5h) and absolute lifetime (7d). |
| `INVOK_AUTH_MAX_FAILED_ATTEMPTS` / `LOCKOUT_DURATION_MINUTES` | `5` / `5` | Brute-force lockout threshold and duration. |
| `INVOK_UNVERIFIED_ACCOUNT_WINDOW_HOURS` / `EMAIL_VERIFICATION_CODE_TTL_HOURS` | `24` / `24` | Grace window and verification code TTL. |
| `INVOK_LOCAL_BOOTSTRAP_ENABLED` / `USERNAME` / `PASSWORD` / `EMAIL` | `true` / `admin` / `admin1234` / `admin@invok.local` | Auto-creates default admin when DB is empty in `local`/`dev`. |
| `INVOK_MCP_VALIDATE_ORIGIN` | `true` | Enforce origin validation on `/mcp` requests. |
| `INVOK_MCP_SERVER_NAME` / `VERSION` | `Invok` / `0.1.0` | Reported in MCP `initialize` `serverInfo`. |
| `INVOK_MEMORY_TOOLS_ENABLED` | `false` | Enables `invok_*_intent` and `invok_*_knowledge` native tools. |
| `RESEND_API_KEY` / `RESEND_FROM` | *(empty)* / `Invok <onboarding@resend.dev>` | Transactional email delivery via Resend (logs dev codes when unset). |

### Quotas, Sandbox & Analytics Retention
| Variable | Default | Description |
| --- | --- | --- |
| `INVOK_QUOTA_FREE_MAX_PROVIDERS` / `TOOLS` / `MONTHLY_EXECUTIONS` | `0` / `0` / `0` | Optional limits for registered accounts (`0` = unlimited). |
| `INVOK_QUOTA_TEST_MAX_PROVIDERS` / `TOOLS` / `TOTAL_EXECUTIONS` | `2` / `5` / `50` | Limits for `TEST` sandbox accounts. |
| `INVOK_SANDBOX_TTL_HOURS` / `MAX_ACTIVE_TENANTS` | `48` / `150` | Ephemeral sandbox expiration and active cap. |
| `INVOK_SANDBOX_RATE_LIMIT_MAX_PER_IP` / `WINDOW_HOURS` | `3` / `24` | Quick-test sandbox creation rate limit per IP. |
| `INVOK_REGISTER_RATE_LIMIT_MAX_PER_IP` / `WINDOW_HOURS` | `5` / `24` | Account registration rate limit per IP. |
| `INVOK_ANALYTICS_RETENTION_DAYS` | `0` | Automatic cleanup threshold for old `tool_execution_logs` (`0` disables auto-purge). |

### Production Checklist (`INVOK_ENV=prod`)

Before deploying to production:
1. Set `INVOK_ENV=prod`.
2. Generate a random `INVOK_ENCRYPTION_KEY` (>= 32 chars).
3. Set `INVOK_BASE_URL` to your HTTPS public domain (and add any custom frontend origins to `INVOK_ALLOWED_ORIGINS`).
4. Set `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`.
5. Set `INVOK_LOCAL_BOOTSTRAP_ENABLED=false`.
6. Set `RESEND_API_KEY` (and `INVOK_REQUIRE_EMAIL_VERIFICATION=true` if public signups are open).
7. Configure `INVOK_CLIENT_IP_MODE` appropriately when running behind Nginx, Caddy, or Cloudflare so rate limiters see real client IPs.

---

## 7. Docker / VPS Deployment & Observability

### Docker Compose (1-Command Quick Start)

Start **Invok + PostgreSQL 16** locally with one command:

```bash
docker compose up --build -d
```

- Web UI & MCP endpoint: `http://localhost:8080` (`admin` / `admin1234` in default `local` mode).
- To reach services running directly on your host machine (such as local **Odoo** on `8069` or **Postiz** on `4007`) from inside the container, use `http://host.docker.internal:<port>` as the provider `baseUrl` (`host.docker.internal` is mapped automatically via `extra_hosts`).
- Stop services: `docker compose down` (add `-v` to wipe the `invok_pgdata` volume).

> For `INVOK_ENV=prod`, provide a strong `INVOK_ENCRYPTION_KEY`, set `INVOK_BASE_URL` and `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`, and disable `INVOK_LOCAL_BOOTSTRAP_ENABLED`.

### Multi-Stage Docker Build (Manual)

[`Dockerfile`](Dockerfile) builds the release binary with `rust:1.93-slim-bookworm` and runs as non-root in `gcr.io/distroless/cc-debian12:nonroot`:

1. Ensure the Angular frontend bundle exists in `static/browser`:
   ```bash
   cd frontend && npx ng build --output-path ../static && cd ..
   ```
2. Build and run the image from the repository root:
   ```bash
   docker build -t invok-rs:latest .
   docker run -d --name invok-rs \
     -p 8080:8080 \
     --env-file .env.prod \
     invok-rs:latest
   ```
   The image defaults to `INVOK_LOG_FORMAT=json` and `INVOK_STATIC_DIR=/app/static/browser`.

### Health, Documentation & Logging Endpoints

- `GET /healthz` — liveness check (`{"status":"ok"}`).
- `GET /readyz` — readiness check verifying PostgreSQL connectivity, uptime, and cache counts (`{"status":"ready","database":"ok",...}`).
- `GET /public/invok/guide/v1?lang=es|en` — public JSON setup specification for humans and agents.
- `GET /llms.txt` — LLM-readable context file served from static assets or working root.
- **Request Tracing**: Every response includes `X-Request-Id`, correlated across structured `tracing` logs.

---

## 8. Development & Verification Commands

Run inside `invok-rs/`:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test          # unit tests + proptest property-based tests
cargo kani          # formal verification proofs (security_policy + ssrf)
cargo build --release
```

### Formal Verification & Property Testing

- **Kani (`#[kani::proof]`)**: Exhaustively proves the pure Zero-Trust security core across all symbolic inputs in [`src/security_policy.rs`](src/security_policy.rs) (route/credential isolation, token scopes, fail-closed `invok_import_recipe`, overflow-safe quota checks) and [`src/util/ssrf.rs`](src/util/ssrf.rs) (all IPv4/IPv6 private, special-use, mapped/NAT64, and metadata addresses). Install once via `cargo install --locked kani-verifier && cargo kani setup`.
- **Proptest (`tests/property_tests.rs`)**: Fuzzes template JSON escaping, TOON serialization, `<UntrustedExternalContent>` tag breakout resistance, SSRF IP/hostname checks, AES-256-GCM round-trips, the pure-Rust YAML parser, egress secret scrubbing (JWT/PEM/PKCS#8/generic tokens), log obfuscation, CSRF origin normalization, client IP anti-spoofing, OpenAPI parsing & `slugify`, RFC 4180 CSV round-trips, PKWARE ZIP/CRC32 archives, and MCP/n8n exporter sanitizers.
- **CI**: [`.github/workflows/ci.yml`](.github/workflows/ci.yml) runs `rust-ci` and `kani-formal-verification` on pushes and PRs.

*(In air-gapped or proxy-restricted environments where crates.io TLS is unavailable, append `--offline` to `cargo clippy`, `cargo test`, and `cargo build`.)*

---

## 9. License

**Invok (`invok-rs`)** is open-source software licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [`LICENSE`](LICENSE) for the full license text.
