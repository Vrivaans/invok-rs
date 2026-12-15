use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;

use crate::state::AppState;

pub async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

pub async fn readyz(State(state): State<AppState>) -> impl IntoResponse {
    let db_ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    let uptime_secs = state.started_at.elapsed().as_secs();
    let cached_tenants = state.tool_cache.tenant_count();
    let cached_tools = state.tool_cache.total_tool_count();

    if db_ok {
        (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "database": "ok",
                "uptimeSeconds": uptime_secs,
                "cachedTenants": cached_tenants,
                "cachedTools": cached_tools
            })),
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "not_ready",
                "database": "error",
                "uptimeSeconds": uptime_secs
            })),
        )
    }
}
