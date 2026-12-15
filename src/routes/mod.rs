pub mod analytics;
pub mod auth;
pub mod export;
pub mod frontend_keys;
pub mod health;
pub mod import;
pub mod mcp;
pub mod providers;
pub mod public_guide;
pub mod recipes;
pub mod setup;
pub mod spa;
pub mod tokens;
pub mod tools;

use axum::middleware;
use axum::routing::{get, patch, post};
use axum::Router;

use crate::middleware::admin_session::admin_session_middleware;
use crate::middleware::csrf::csrf_origin_middleware;
use crate::middleware::mcp_origin::mcp_origin_middleware;
use crate::middleware::request_id::request_id_middleware;
use crate::middleware::token_auth::token_or_frontend_key_middleware;
use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let public_auth_routes = Router::new()
        .route("/admin/auth/status", get(auth::get_status))
        .route("/admin/auth/session", get(auth::get_session))
        .route("/admin/auth/register", post(auth::register))
        .route("/admin/auth/quick-test", post(auth::quick_test))
        .route("/admin/auth/login", post(auth::login))
        .route(
            "/admin/auth/request-verification-email",
            post(auth::request_verification_email),
        )
        .route("/admin/auth/logout", post(auth::logout))
        .route("/admin/auth/verify-email", post(auth::verify_email))
        .route(
            "/admin/auth/resend-verification",
            post(auth::resend_verification),
        )
        .route("/admin/auth/forgot-password", post(auth::forgot_password))
        .route("/admin/auth/reset-password", post(auth::reset_password));

    let admin_protected_routes = Router::new()
        .route("/admin/setup/status", get(setup::setup_status))
        .route(
            "/admin/onboarding/complete",
            post(setup::complete_onboarding),
        )
        .route("/admin/token/status", get(tokens::status))
        .route("/admin/token/regenerate", post(tokens::regenerate_primary))
        .route("/admin/token/list", get(tokens::list))
        .route("/admin/token", post(tokens::create))
        .route(
            "/admin/token/{id}",
            axum::routing::put(tokens::update).delete(tokens::delete),
        )
        .route(
            "/admin/token/{id}/regenerate",
            post(tokens::regenerate_by_id),
        )
        .route(
            "/admin/token/llm-import",
            get(tokens::get_llm_import_setting).put(tokens::update_llm_import_setting),
        )
        .route(
            "/api/keys",
            get(frontend_keys::list_keys).post(frontend_keys::create_key),
        )
        .route(
            "/api/keys/{id}",
            axum::routing::delete(frontend_keys::delete_key),
        )
        .route(
            "/admin/providers",
            get(providers::list_providers).post(providers::create_provider),
        )
        .route(
            "/admin/providers/{id}",
            get(providers::get_provider)
                .put(providers::update_provider)
                .delete(providers::delete_provider),
        )
        .route(
            "/admin/providers/{id}/tools/status",
            patch(providers::update_provider_tools_status)
                .put(providers::update_provider_tools_status),
        )
        .route(
            "/admin/tools/api",
            get(tools::list_tools).post(tools::create_tool),
        )
        .route("/admin/tools/api/batch", post(tools::create_tools_batch))
        .route("/admin/tools/api/cache/refresh", post(tools::refresh_cache))
        .route(
            "/admin/tools/api/{id}",
            get(tools::get_tool)
                .put(tools::update_tool)
                .delete(tools::delete_tool),
        )
        .route(
            "/admin/tools/api/{id}/status",
            patch(tools::update_tool_status).put(tools::update_tool_status),
        )
        .route("/admin/tools/api/{id}/validate", post(tools::validate_tool))
        .route("/admin/tools/api/{id}/test", post(tools::test_tool))
        .route("/admin/analytics/summary", get(analytics::get_summary))
        .route(
            "/admin/analytics/logs",
            get(analytics::get_logs).delete(analytics::delete_logs),
        )
        .route(
            "/admin/analytics/logs/export",
            get(analytics::export_logs_csv),
        )
        .route("/api/import", post(import::import_providers))
        .route("/api/import/", post(import::import_providers))
        .route("/api/import/providers", post(import::import_providers))
        .route("/api/export/providers", get(export::export_providers))
        .route("/api/export/mcp-bridge", get(export::export_mcp_bridge))
        .route("/api/export/n8n-workflow", get(export::export_n8n_workflow))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            admin_session_middleware,
        ));

    let csrf_wrapped_admin_and_keys = Router::new()
        .merge(public_auth_routes)
        .merge(admin_protected_routes)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let api_v1_routes = Router::new()
        .route(
            "/api/v1/recipes/openapi.json",
            get(recipes::get_openapi_spec),
        )
        .route("/api/v1/execute/{tool_code}", post(recipes::execute_tool))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            token_or_frontend_key_middleware,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let mcp_routes = Router::new()
        .route(
            "/mcp",
            post(mcp::post_json_rpc)
                .get(mcp::get_mcp_method_not_allowed)
                .delete(mcp::delete_mcp_method_not_allowed),
        )
        .route(
            "/mcp/",
            post(mcp::post_json_rpc)
                .get(mcp::get_mcp_method_not_allowed)
                .delete(mcp::delete_mcp_method_not_allowed),
        )
        .route("/mcp/tools/list", get(mcp::legacy_tools_list))
        .route("/mcp/tools/call", post(mcp::legacy_tools_call))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            token_or_frontend_key_middleware,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            mcp_origin_middleware,
        ));

    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/public/invok/guide/v1", get(public_guide::get_guide))
        .route("/public/invok/guide", get(public_guide::get_guide))
        .merge(csrf_wrapped_admin_and_keys)
        .merge(api_v1_routes)
        .merge(mcp_routes)
        .fallback(spa::serve_spa)
        .layer(middleware::from_fn(request_id_middleware))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::config::AppConfig;
    use crate::state::AppRuntime;

    fn test_router() -> Router {
        let config = AppConfig::from_env();
        let db = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost:5432/invok")
            .unwrap();
        let runtime = AppRuntime::build(config, db).unwrap();
        build_router(runtime.state)
    }

    #[tokio::test]
    async fn healthz_and_auth_guards_work() {
        let app = test_router();

        // 1. /healthz -> 200 OK with X-Request-Id header
        let resp = app
            .clone()
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().contains_key("x-request-id"));
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "ok");

        // 2. CSRF blocks cross-site POST /admin/auth/login
        let resp = app
            .clone()
            .oneshot(
                Request::post("/admin/auth/login")
                    .header("host", "localhost:8080")
                    .header("origin", "https://evil.example")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // 3. Admin session filter blocks unauthenticated GET /admin/providers
        let resp = app
            .clone()
            .oneshot(
                Request::get("/admin/providers")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 4. MCP origin filter blocks mismatched Origin
        let resp = app
            .clone()
            .oneshot(
                Request::post("/mcp")
                    .header("host", "localhost:8080")
                    .header("origin", "https://evil.example")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "Invalid Origin");

        // 5. MCP token filter requires X-Invok-Token
        let resp = app
            .clone()
            .oneshot(
                Request::post("/mcp")
                    .header("host", "localhost:8080")
                    .header("origin", "http://127.0.0.1:8080")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "Missing authentication token");

        // 5b. /api/v1/* strictly requires X-Invok-Token and rejects INVOK_API_KEY cookie alone
        let resp = app
            .clone()
            .oneshot(
                Request::get("/api/v1/recipes/openapi.json")
                    .header("host", "localhost:8080")
                    .header("cookie", "INVOK_API_KEY=ivk_dummy_cookie_only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "Missing authentication token");

        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/v1/execute/some_tool")
                    .header("host", "localhost:8080")
                    .header("origin", "http://127.0.0.1:8080")
                    .header("cookie", "INVOK_API_KEY=ivk_dummy_cookie_only")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "Missing authentication token");

        // 6. Unmatched SPA routes (/home) do NOT hit token_auth middleware
        let resp = app
            .clone()
            .oneshot(Request::get("/home").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_ne!(resp.status(), StatusCode::UNAUTHORIZED);

        // 7. Unknown /api/* paths return 404 (never fall back to index.html)
        let resp = app
            .oneshot(
                Request::get("/api/does-not-exist")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn spa_serves_angular_bundle_and_blocks_traversal() {
        let mut config = AppConfig::from_env();
        let static_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/main/resources/static/browser"
        );
        if !std::path::Path::new(static_path).is_dir() {
            return;
        }
        config.static_dir = Some(static_path.to_string());
        let db = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost:5432/invok")
            .unwrap();
        let runtime = AppRuntime::build(config, db).unwrap();
        let app = build_router(runtime.state);

        let resp = app
            .clone()
            .oneshot(Request::get("/home").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.starts_with("text/html"));
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let html = String::from_utf8_lossy(&body);
        assert!(html.contains("<app-root>"));

        let resp = app
            .oneshot(Request::get("/../Cargo.toml").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("[package]"));
    }
}
