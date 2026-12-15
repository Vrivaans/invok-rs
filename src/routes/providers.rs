use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::services::provider::ApiProviderRequest;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct StatusQuery {
    pub enabled: bool,
}

pub async fn list_providers(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let list = state.provider_service.list_providers(&tenant_id).await?;
    Ok((StatusCode::OK, Json(list)))
}

pub async fn get_provider(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    let item = state.provider_service.get_provider(&tenant_id, id).await?;
    Ok((StatusCode::OK, Json(item)))
}

pub async fn create_provider(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Json(req): Json<ApiProviderRequest>,
) -> Result<impl IntoResponse, AppError> {
    let item = state
        .provider_service
        .create_provider(&tenant_id, req)
        .await?;
    Ok((StatusCode::CREATED, Json(item)))
}

pub async fn update_provider(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    Json(req): Json<ApiProviderRequest>,
) -> Result<impl IntoResponse, AppError> {
    let item = state
        .provider_service
        .update_provider(&tenant_id, id, req)
        .await?;
    Ok((StatusCode::OK, Json(item)))
}

pub async fn delete_provider(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    state
        .provider_service
        .delete_provider(&tenant_id, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn update_provider_tools_status(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    Query(q): Query<StatusQuery>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .provider_service
        .update_provider_tools_status(&tenant_id, id, q.enabled)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}
