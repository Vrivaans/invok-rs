use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateFrontendKeyRequest {
    pub name: Option<String>,
}

pub async fn list_keys(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let keys = state.frontend_key_service.list_keys(&tenant_id).await?;
    Ok((StatusCode::OK, Json(keys)))
}

pub async fn create_key(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    body: Option<Json<CreateFrontendKeyRequest>>,
) -> Result<impl IntoResponse, AppError> {
    let name = body
        .and_then(|b| b.0.name)
        .unwrap_or_else(|| "New API Key".to_string());
    let raw_key = state
        .frontend_key_service
        .generate_key(&tenant_id, &name)
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "rawKey": raw_key,
            "message": "Guard this key securely. It will not be shown again."
        })),
    ))
}

pub async fn delete_key(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    state
        .frontend_key_service
        .delete_key(&tenant_id, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
