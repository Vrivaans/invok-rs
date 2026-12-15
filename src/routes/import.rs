use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::state::AppState;

pub async fn import_providers(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    body: String,
) -> Result<impl IntoResponse, AppError> {
    state.import_service.import_raw(&tenant_id, &body).await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "message": "Import successful" })),
    ))
}
