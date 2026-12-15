use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::services::tool::{CreateApiToolRequest, UpdateApiToolRequest};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ToolStatusQuery {
    pub enabled: bool,
}

pub async fn create_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Json(req): Json<CreateApiToolRequest>,
) -> Result<impl IntoResponse, AppError> {
    state.tool_service.create_tool(&tenant_id, req).await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "statusCode": 200, "message": "Tool creada correctamente" })),
    ))
}

pub async fn create_tools_batch(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Json(reqs): Json<Vec<CreateApiToolRequest>>,
) -> Result<impl IntoResponse, AppError> {
    let count = state
        .tool_service
        .create_tools_batch(&tenant_id, reqs)
        .await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "statusCode": 200,
            "message": format!("{count} tools creadas correctamente")
        })),
    ))
}

pub async fn update_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateApiToolRequest>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state.tool_service.update_tool(&tenant_id, id, req).await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn get_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state.tool_service.get_tool(&tenant_id, id).await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn list_tools(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state.tool_service.list_tools(&tenant_id).await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn delete_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    state.tool_service.delete_tool(&tenant_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn update_tool_status(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    Query(q): Query<ToolStatusQuery>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .tool_service
        .update_tool_status(&tenant_id, id, q.enabled)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn validate_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AppError> {
    let resp = state
        .tool_service
        .validate_tool_health(&tenant_id, id)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn test_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Path(id): Path<i64>,
    body: Option<Json<Map<String, Value>>>,
) -> Result<impl IntoResponse, AppError> {
    let params = body.map(|b| b.0).unwrap_or_default();
    let resp = state
        .execution_service
        .test_api_tool(&tenant_id, id, params)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn refresh_cache(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<impl IntoResponse, AppError> {
    let count = state.tool_cache.refresh_cache(&tenant_id).await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "statusCode": 200,
            "message": format!("Caché de herramientas actualizada para el tenant actual ({count} tools)")
        })),
    ))
}
