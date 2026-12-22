[English](README.md) | Español

# Invok (`invok-rs`)

**Invok (`invok-rs`)** es la implementación en Rust (**Tokio + Axum + SQLx + Reqwest**) del gateway dinámico API-a-MCP de **Invok**. Permite conectar clientes MCP (Model Context Protocol), LLMs y motores de automatización (como n8n) con cualquier API REST configurada en tiempo de ejecución — sin programar plugins MCP individuales por cada servicio.

---

## 1. Resumen y diferencias frente a la versión Java

`invok-rs` reemplaza el peso en memoria de la JVM por un binario nativo liviano pensado para ejecución local, contenedores y VPS de bajo consumo:

- **Stack**: Rust (edición 2021), `tokio`, `axum` 0.8, `sqlx` 0.8 (PostgreSQL), `reqwest` 0.12 (`rustls-tls`), `aes-gcm`, `bcrypt`, `tracing`.
- **Consumo y arranque**: arranque por debajo del segundo y ~23–28 MB RSS observados en binario `debug` (menor aún compilando con `--release`).
- **Base de datos**: inicialización automática e idempotente mediante un único [`schema.sql`](schema.sql) con 9 tablas (`admin_credentials`, `access_tokens`, `frontend_api_keys`, `api_providers`, `api_tools`, `tool_parameters`, `tool_execution_logs`, `intent_memories`, `knowledge_memories`) — sin Flyway ni Hibernate.
- **Funcionalidades omitidas intencionalmente**:
  - **OAuth2 Authorization Code / Presets de OAuth** (siguen soportados `API_KEY`, `BEARER_TOKEN`, `BASIC_AUTH` y **Dynamic Auth** con renovación automática ante `401`).
  - **Sección y herramientas de Tareas (`task_memory` / `invok_*_task`)**: eliminadas para mantener Invok enfocado en su rol de puente entre sistemas y APIs.
- **Endurecimiento de seguridad respecto a Java**:
  - Separación estricta entre cookies del navegador y tokens programáticos `X-Invok-Token` en `/api/v1/*`.
  - Bloqueo por defecto (opt-in exclusivo de Admin) para la herramienta `invok_import_recipe`.

---

## 2. Arquitectura y modelo de seguridad

### Fronteras de autenticación

Invok separa las credenciales en tres planos independientes para proteger el panel administrativo y aislar lo que puede hacer un LLM frente a la sesión del usuario:

| Credencial | Rutas permitidas | Emisor / Uso | Detalles |
| --- | --- | --- | --- |
| Cookie `INVOK_SESSION` | `/admin/*`, `/api/keys*`, `/api/import*`, `/api/export/*` | Administrador humano (UI) | Sesión con expiración por inactividad + vida máxima y protección CSRF/Origin. Nunca acepta `X-Invok-Token`. |
| Cookie `INVOK_API_KEY` (`ivk_*`) | **Únicamente** `GET /mcp/tools/list` | Indicador de estado en el Frontend | Clave dinámica generada por inicio de sesión. Es rechazada (`401`) en `POST /mcp` y `/api/v1/*`. |
| Header `X-Invok-Token` (PAT) | `POST /mcp`, `POST /mcp/`, `POST /mcp/tools/call`, `/api/v1/*` | Clientes MCP, LLMs, n8n, scripts | Admite tokens Admin y tokens restringidos (`readOnly`, `allowedToolCodes`, vencimiento). |

### Scopes de tokens (Admin vs. Usuarios Extra)

- **Tokens Admin (`admin: true`)**: pueden ejecutar todas las tools API habilitadas del tenant y las herramientas nativas de sistema (`invok_guide`, `invok_refresh_tool_cache`, e `invok_import_recipe` solo si el administrador la habilitó explícitamente en la cuenta).
- **Tokens Restringidos / Usuarios Extra (`admin: false`)**:
  - `readOnly: true` bloquea cualquier tool cuyo método no sea `GET` (`POST`, `PUT`, `PATCH`, `DELETE`).
  - `allowedToolCodes` limita qué códigos de herramientas aparecen en `tools/list` y pueden ejecutarse vía `tools/call` o `/api/v1/execute/*`.
  - Fecha límite opcional (`expiresAt`).
  - Nunca tienen permiso para ejecutar herramientas nativas `invok_*`.

### Política de seguridad para `invok_import_recipe` (apagada por defecto)

Por diseño, el alta de APIs y endpoints en Invok es manual desde la interfaz web para evitar que un LLM manipulado o infectado (*prompt injection*) registre endpoints maliciosos por su cuenta:

- En base de datos, **`allow_llm_import` nace en `FALSE`** dentro de `admin_credentials`.
- Mientras esté desactivada, `invok_import_recipe` permanece **oculta** en `tools/list` y **bloqueada** (`Permission denied`) en `tools/call`.
- Solo el administrador humano desde la pantalla **Invok Token → Importación de herramientas vía LLM** (`GET` / `PUT /admin/token/llm-import`) puede activarla tras aceptar explícitamente una casilla de advertencia de riesgo de seguridad.
- Incluso activada para la cuenta, **únicamente un `X-Invok-Token` Admin puede verla y usarla**; el resto de los tokens restringidos nunca tienen acceso a importar.

### Capas adicionales de defensa

- **Cifrado en reposo**: API keys, claves secundarias y payloads de autenticación dinámica cifrados con AES-256-GCM (prefijo `v3:` con derivación HKDF-SHA256).
- **Guardia SSRF**: todas las llamadas salientes usan `reqwest` con `redirect::Policy::none()` y un resolver DNS custom (`SsrfSafeResolver`) que bloquea IPs de metadata cloud (`169.254.169.254`) y redes privadas/loopback (cuando `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`).
- **Validación CSRF y Origin**: chequeo estricto de `Origin`, `Referer` y `Sec-Fetch-Site` en operaciones mutantes del panel y `POST /mcp` (`INVOK_MCP_VALIDATE_ORIGIN`).
- **Protección de contexto y logs**: respuestas externas envueltas en `<UntrustedExternalContent>` y serializadas con **TOON**; parámetros filtrados por `egress_scrubber` y logs ofuscados por `LogObfuscator`.

---

## 3. Inicio rápido en local

### Requisitos previos

- **Rust** (stable, `1.93` o superior)
- **PostgreSQL 15+**
- **Node.js y Angular CLI** (solo si necesitás recompilar el frontend en `frontend/` hacia `static/`)

### Pasos

1. **Crear la base de datos en PostgreSQL**:
   ```bash
   createdb -U postgres invok
   ```

2. **Configurar variables de entorno** (desde la raíz del proyecto `invok-rs`):
   ```bash
   cp .env.example .env
   ```
   Ajustá `DATABASE_URL` en `.env` según tu instancia local.

3. **Compilar el frontend Angular** (si todavía no existe `static/browser`):
   ```bash
   cd frontend
   npm install
   npx ng build --output-path ../static
   cd ..
   ```

4. **Levantar el servidor**:
   ```bash
   cargo run
   # O compilar el binario optimizado:
   cargo build --release
   ./target/release/invok-rs
   ```

5. **Ingresar en local**:
   Abrí `http://localhost:8080`. Con `INVOK_ENV=local` e `INVOK_LOCAL_BOOTSTRAP_ENABLED=true`, Invok crea automáticamente el administrador inicial (`FREE`) si la tabla `admin_credentials` está vacía:
   - **Usuario**: `admin`
   - **Contraseña**: `admin1234`
   - **Email**: `admin@invok.local`

> Nota: Los usuarios sandbox (`POST /admin/auth/quick-test`) y cuentas locales `@invok.local` omiten la verificación por email únicamente cuando `INVOK_ENV` es `local` o `dev`.

---

## 4. Conectar clientes MCP e integraciones externas

### MCP Streamable HTTP (Antigravity, Claude, Cursor, etc.)

Pegá el siguiente bloque en la configuración MCP de tu cliente usando tu `X-Invok-Token`:

```json
{
  "mcpServers": {
    "invok": {
      "type": "streamable-http",
      "url": "http://127.0.0.1:8080/mcp",
      "headers": {
        "X-Invok-Token": "PEGA_AQUI_TU_RAW_TOKEN"
      }
    }
  }
}
```

También se mantienen los endpoints legacy `GET /mcp/tools/list` y `POST /mcp/tools/call` (este último exige estrictamente `X-Invok-Token`).

### Intermediario REST y n8n (`/api/v1/*`)

Invok puede actuar como gateway REST centralizado para automatizaciones en **n8n**, scripts o clientes OpenAPI usando `X-Invok-Token`:

- **Especificación OpenAPI 3.0.1**: `GET /api/v1/recipes/openapi.json` (con header `X-Invok-Token`).
- **Ejecutar tool por código**:
  ```bash
  curl -X POST http://127.0.0.1:8080/api/v1/execute/open_meteo_forecast \
    -H "Content-Type: application/json" \
    -H "X-Invok-Token: TU_RAW_TOKEN" \
    -d '{"latitude": -34.60, "longitude": -58.38, "current_weather": "true"}'
  ```

> Ningún endpoint bajo `/api/v1/*` acepta la cookie `INVOK_API_KEY` del navegador.

### Importadores y exportadores (`INVOK_SESSION`)

- **Importar** (`POST /api/import`, `/api/import/`, `/api/import/providers`): soporta recetas JSON de Invok y especificaciones OpenAPI 3.x / Swagger 2.0 en JSON o YAML.
- **Exportar**:
  - `GET /api/export/providers`: receta JSON de Invok sanitizada (credenciales enmascaradas como `<YOUR_API_KEY>`).
  - `GET /api/export/n8n-workflow`: flujo JSON listo para importar en n8n.
  - `GET /api/export/mcp-bridge?name=...`: archivo ZIP con el código fuente del puente stdio en Go.
- *(Nota de cuotas: las cuentas sandbox `TEST` reciben `403 Forbidden` en OpenAPI y exportaciones.)*

---

## 5. Herramientas nativas MCP (`invok_*`)

Las herramientas nativas solo están disponibles para **tokens Admin** (`admin: true`):

| Herramienta | Estado por defecto | Función |
| --- | --- | --- |
| `invok_guide` | **Activa** | Devuelve guía de configuración y plantilla de recetas (`api_name`, `goal`, `lang`). |
| `invok_refresh_tool_cache` | **Activa** | Recarga desde PostgreSQL la caché en memoria de tools del tenant. |
| `invok_import_recipe` | **Desactivada (Opt-in)** | Importa una receta JSON o spec OpenAPI. Requiere que el humano active `allow_llm_import` en la UI **y** usar un `X-Invok-Token` Admin. |
| `invok_save_intent`, `invok_get_intent`, `invok_complete_intent`, `invok_delete_intent` | **Desactivadas** (`INVOK_MEMORY_TOOLS_ENABLED=false`) | Checkpoints de intención guardados en `intent_memories`. |
| `invok_save_knowledge`, `invok_search_knowledge`, `invok_delete_knowledge` | **Desactivadas** (`INVOK_MEMORY_TOOLS_ENABLED=false`) | Base de conocimiento estructurada guardada en `knowledge_memories`. |

---

## 6. Variables de entorno (`.env`)

Todas las variables disponibles están declaradas en [`.env.example`](.env.example):

### Núcleo, servidor y base de datos
| Variable | Valor por defecto | Descripción |
| --- | --- | --- |
| `INVOK_ENV` | `local` | Modo de ejecución (`local`, `dev`, `prod`). |
| `INVOK_HOST` / `INVOK_PORT` | `0.0.0.0` / `8080` | Dirección y puerto de escucha. |
| `INVOK_BASE_URL` | `http://localhost:8080` | URL pública base (usada para confianza de origen CSRF y enlaces). |
| `INVOK_LOG_FORMAT` | `pretty` | `pretty` o `json` (`RUST_LOG` controla el nivel). |
| `INVOK_STATIC_DIR` | *(autodetección)* | Ruta al directorio compilado `browser/` de Angular (`./static/browser` o `../src/main/resources/static/browser`). |
| `DATABASE_URL` | `postgres://postgres:postgres@localhost:5432/invok` | Cadena de conexión PostgreSQL. |
| `INVOK_DB_MAX_CONNECTIONS` / `MIN` | `20` / `5` | Tamaño del pool SQLx. |

### Seguridad, criptografía y red
| Variable | Valor por defecto | Descripción |
| --- | --- | --- |
| `INVOK_ENCRYPTION_KEY` | `invok-local-dev-key-change-in-prod` | Clave maestra para AES-256-GCM. **En `INVOK_ENV=prod` el servidor aborta si es débil (< 16 caracteres) o usa la de desarrollo.** |
| `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS` | `true` (poner `false` en `prod`) | Permite o bloquea destinos privados/loopback. Las IPs de metadata siempre quedan bloqueadas. |
| `INVOK_SSRF_ALLOWED_HOSTS` | *(vacío)* | Lista blanca de hosts separados por coma. |
| `INVOK_CSRF_ORIGIN_VALIDATION` | `true` | Valida origen CSRF en endpoints mutantes y sesiones admin. |
| `INVOK_ALLOWED_ORIGINS` | *(vacío)* | Orígenes adicionales permitidos separados por coma. |
| `INVOK_CLIENT_IP_MODE` | `auto` | Modo de extracción de IP real (`auto`, `direct`, `cloudflare`, etc.). |
| `INVOK_HTTP_CONNECT_TIMEOUT_SECS` / `READ` | `10` / `120` | Timeouts de red hacia APIs externas. |

### Auth, sesiones, MCP y correo
| Variable | Valor por defecto | Descripción |
| --- | --- | --- |
| `INVOK_COOKIE_SECURE` | `auto` | `auto`, `true` o `false` (`true` detrás de HTTPS). |
| `INVOK_REQUIRE_EMAIL_VERIFICATION` | `false` | Exige verificar el email antes de usar UI o puente en entornos no locales. |
| `INVOK_SESSION_TIMEOUT_MINUTES` / `MAX_LIFETIME_HOURS` | `300` / `168` | Expiración por inactividad (5 h) y vida máxima (7 días). |
| `INVOK_AUTH_MAX_FAILED_ATTEMPTS` / `LOCKOUT_DURATION_MINUTES` | `5` / `5` | Bloqueo ante intentos fallidos de login. |
| `INVOK_UNVERIFIED_ACCOUNT_WINDOW_HOURS` / `EMAIL_VERIFICATION_CODE_TTL_HOURS` | `24` / `24` | Ventana de gracia y TTL del código de verificación. |
| `INVOK_LOCAL_BOOTSTRAP_ENABLED` / `USERNAME` / `PASSWORD` / `EMAIL` | `true` / `admin` / `admin1234` / `admin@invok.local` | Crea usuario inicial si la DB está vacía en `local`/`dev`. |
| `INVOK_MCP_VALIDATE_ORIGIN` | `true` | Valida cabecera `Origin` en `/mcp`. |
| `INVOK_MCP_SERVER_NAME` / `VERSION` | `Invok` / `0.1.0` | Metadatos devueltos en `initialize` (`serverInfo`). |
| `INVOK_MEMORY_TOOLS_ENABLED` | `false` | Habilita las 7 tools nativas de memoria (`intent` y `knowledge`). |
| `RESEND_API_KEY` / `RESEND_FROM` | *(vacío)* / `Invok <onboarding@resend.dev>` | Envío de emails con Resend (en local imprime códigos por consola si está vacío). |

### Cuotas, sandbox y retención de analíticas
| Variable | Valor por defecto | Descripción |
| --- | --- | --- |
| `INVOK_QUOTA_FREE_MAX_PROVIDERS` / `TOOLS` / `MONTHLY_EXECUTIONS` | `0` / `0` / `0` | Límites opcionales para cuentas registradas (`0` = sin límite). |
| `INVOK_QUOTA_TEST_MAX_PROVIDERS` / `TOOLS` / `TOTAL_EXECUTIONS` | `2` / `5` / `50` | Límites de cuentas sandbox `TEST`. |
| `INVOK_SANDBOX_TTL_HOURS` / `MAX_ACTIVE_TENANTS` | `48` / `150` | TTL y límite simultáneo de sandboxes efímeros. |
| `INVOK_SANDBOX_RATE_LIMIT_MAX_PER_IP` / `WINDOW_HOURS` | `3` / `24` | Rate limit por IP para crear sandboxes. |
| `INVOK_REGISTER_RATE_LIMIT_MAX_PER_IP` / `WINDOW_HOURS` | `5` / `24` | Rate limit por IP para registros. |
| `INVOK_ANALYTICS_RETENTION_DAYS` | `0` | Días de retención en `tool_execution_logs` (`0` desactiva limpieza automática). |

### Checklist mínimo para producción (`INVOK_ENV=prod`)

1. Definir `INVOK_ENV=prod`.
2. Configurar una `INVOK_ENCRYPTION_KEY` aleatoria (>= 32 caracteres).
3. Apuntar `INVOK_BASE_URL` al dominio HTTPS real (y sumar orígenes extra en `INVOK_ALLOWED_ORIGINS` si aplica).
4. Fijar `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`.
5. Fijar `INVOK_LOCAL_BOOTSTRAP_ENABLED=false`.
6. Cargar `RESEND_API_KEY` (y `INVOK_REQUIRE_EMAIL_VERIFICATION=true` si vas a abrir registro público).
7. Configurar `INVOK_CLIENT_IP_MODE` acorde a tu reverse proxy (Nginx, Caddy o Cloudflare).

---

## 7. Despliegue con Docker / VPS y observabilidad

### Docker Compose (arranque en 1 comando)

Levantá **Invok + PostgreSQL 16** en local con un solo comando:

```bash
docker compose up --build -d
```

- UI web y endpoint MCP: `http://localhost:8080` (`admin` / `admin1234` por defecto en modo `local`).
- Si querés conectar servicios que corren en tu máquina host (por ejemplo **Odoo** en `8069` o **Postiz** en `4007`) desde el contenedor, usá `http://host.docker.internal:<puerto>` como `baseUrl` del provider (`host.docker.internal` queda mapeado automáticamente mediante `extra_hosts`).
- Para detenerlo: `docker compose down` (agregá `-v` para borrar el volumen `invok_pgdata`).

> En producción (`INVOK_ENV=prod`), definí una `INVOK_ENCRYPTION_KEY` fuerte, configurá `INVOK_BASE_URL` e `INVOK_SSRF_ALLOW_PRIVATE_NETWORKS=false`, y desactivá `INVOK_LOCAL_BOOTSTRAP_ENABLED`.

### Imagen multi-stage (manual)

El [`Dockerfile`](Dockerfile) compila el binario `--release` en `rust:1.93-slim-bookworm` y corre como usuario sin privilegios sobre `gcr.io/distroless/cc-debian12:nonroot`:

1. Compilar primero el bundle Angular dentro de `static/browser`:
   ```bash
   cd frontend && npx ng build --output-path ../static && cd ..
   ```
2. Construir y levantar la imagen desde la raíz del proyecto:
   ```bash
   docker build -t invok-rs:latest .
   docker run -d --name invok-rs \
     -p 8080:8080 \
     --env-file .env.prod \
     invok-rs:latest
   ```
   Por defecto en el contenedor quedan activos `INVOK_LOG_FORMAT=json` e `INVOK_STATIC_DIR=/app/static/browser`.

### Salud, documentación y trazabilidad

- `GET /healthz` — liveness probe (`{"status":"ok"}`).
- `GET /readyz` — readiness probe con chequeo real a PostgreSQL, uptime y tamaño de caché (`{"status":"ready","database":"ok",...}`).
- `GET /public/invok/guide/v1?lang=es|en` — especificación JSON pública para agentes y humanos.
- `GET /llms.txt` — contexto legible por LLMs.
- **Trazabilidad**: cada respuesta incluye `X-Request-Id` correlacionado con los logs de `tracing`.

---

## 8. Comandos de desarrollo y verificación

Ejecutar dentro de `invok-rs/`:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test          # tests unitarios + tests basados en propiedades (proptest)
cargo kani          # pruebas formales (security_policy + ssrf)
cargo build --release
```

### Verificación formal y property testing

- **Kani (`#[kani::proof]`)**: demuestra exhaustivamente el núcleo puro *Zero-Trust* en [`src/security_policy.rs`](src/security_policy.rs) (aislamiento de rutas y credenciales, scopes de tokens, `invok_import_recipe` fail-closed y límites de cuota sin overflow) y [`src/util/ssrf.rs`](src/util/ssrf.rs) (todo el espacio IPv4/IPv6 privado, reservado, mapeado/NAT64 y metadata cloud). Instalación única: `cargo install --locked kani-verifier && cargo kani setup`.
- **Proptest (`tests/property_tests.rs`)**: prueba con entradas aleatorias el escape JSON de templates, serialización TOON, resistencia a escape de etiquetas `<UntrustedExternalContent>`, validación SSRF, cifrado AES-256-GCM, parser YAML, egress scrubber (JWT/PEM/PKCS#8/tokens genéricos), ofuscación de logs, normalización de origen CSRF, anti-spoofing de IP de cliente, parser OpenAPI y `slugify`, round-trips CSV RFC 4180, archivos ZIP PKWARE/CRC32 y sanitizers de exportadores MCP/n8n.
- **CI**: [`.github/workflows/ci.yml`](.github/workflows/ci.yml) ejecuta `rust-ci` y `kani-formal-verification` en cada push/PR.

*(En entornos sin acceso directo a crates.io, agregar `--offline` a `cargo clippy`, `cargo test` y `cargo build`.)*

---

## 9. Licencia

**Invok (`invok-rs`)** es software libre publicado bajo la licencia **GNU Affero General Public License v3.0 (AGPL-3.0)**. Consultá [`LICENSE`](LICENSE) para el texto completo.
