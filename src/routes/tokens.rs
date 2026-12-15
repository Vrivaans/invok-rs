use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::services::access_token::{
    CreateAccessTokenRequest, LlmImportSettingResponse, UpdateAccessTokenRequest,
};
use crate::state::AppState;

pub async fn status(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state.access_token_service.get_status(&tenant_id).await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn regenerate_primary(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .access_token_service
        .regenerate_primary_token(&tenant_id)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn list(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state.access_token_service.list_tokens(&tenant_id).await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn create(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Json(req): Json<CreateAccessTokenRequest>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .access_token_service
        .create_token(&tenant_id, req)
        .await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

pub async fn update(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateAccessTokenRequest>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .access_token_service
        .update_token(&tenant_id, id, req)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn regenerate_by_id(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .access_token_service
        .regenerate_token_by_id(&tenant_id, id)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn delete(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    state
        .access_token_service
        .delete_token(&tenant_id, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_llm_import_setting(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let allow_llm_import = state
        .access_token_service
        .is_llm_import_allowed(&tenant_id)
        .await?;
    Ok((
        StatusCode::OK,
        Json(LlmImportSettingResponse { allow_llm_import }),
    ))
}

pub async fn update_llm_import_setting(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Json(req): Json<LlmImportSettingResponse>,
) -> Result<impl IntoResponse, AppError> {
    let allow_llm_import = state
        .access_token_service
        .set_llm_import_allowed(&tenant_id, req.allow_llm_import)
        .await?;
    Ok((
        StatusCode::OK,
        Json(LlmImportSettingResponse { allow_llm_import }),
    ))
}
