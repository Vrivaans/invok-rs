use axum::extract::{Extension, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::error::AppError;
use crate::middleware::context::TenantContext;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    pub ids: Option<String>,
    pub name: Option<String>,
}

fn parse_ids(raw: Option<&str>) -> Option<Vec<i64>> {
    let text = raw.map(str::trim).filter(|s| !s.is_empty())?;
    let parsed: Vec<i64> = text
        .split(',')
        .filter_map(|part| part.trim().parse::<i64>().ok())
        .collect();
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

pub async fn export_providers(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    let ids = parse_ids(q.ids.as_deref());
    let providers = state
        .export_service
        .export_providers(&tenant_id, ids.as_deref())
        .await?;

    let json_bytes =
        serde_json::to_vec(&providers).map_err(|e| AppError::Internal(e.to_string()))?;

    let mut resp = (StatusCode::OK, json_bytes).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=invok_tools_export.json"),
    );
    Ok(resp)
}

pub async fn export_mcp_bridge(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    let ids = parse_ids(q.ids.as_deref());
    let bundle = state
        .mcp_bridge_export_service
        .export_bundle(&tenant_id, ids.as_deref(), q.name.as_deref())
        .await?;

    let disposition = format!("attachment; filename=\"{}\"", bundle.zip_filename);
    let mut resp = (StatusCode::OK, bundle.zip_bytes).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    if let Ok(hv) = HeaderValue::from_str(&disposition) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, hv);
    }
    Ok(resp)
}

pub async fn export_n8n_workflow(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    let ids = parse_ids(q.ids.as_deref());
    let wf = state
        .n8n_export_service
        .export_direct_workflow(&tenant_id, ids.as_deref(), q.name.as_deref())
        .await?;

    let json_bytes = serde_json::to_vec(&wf).map_err(|e| AppError::Internal(e.to_string()))?;
    let mut resp = (StatusCode::OK, json_bytes).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"invok_n8n_workflow.json\""),
    );
    Ok(resp)
}
