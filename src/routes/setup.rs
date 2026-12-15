use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::CookieJar;
use serde_json::json;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::middleware::csrf::SESSION_COOKIE_NAME;
use crate::state::AppState;

pub async fn setup_status(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tool_execution_logs WHERE tenant_id = $1")
            .bind(&tenant_id)
            .fetch_one(&state.db)
            .await
            .map_err(AppError::from_sqlx)?;

    Ok((StatusCode::OK, Json(json!({ "count": count }))))
}

pub async fn complete_onboarding(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    if let Some(sid) = jar.get(SESSION_COOKIE_NAME).map(|c| c.value()) {
        state.auth_service.complete_onboarding(sid).await?;
    }
    Ok((StatusCode::OK, Json(json!({ "success": true }))))
}
