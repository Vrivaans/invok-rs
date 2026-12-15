use axum::extract::{Extension, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde::Deserialize;

use crate::error::{AppError, AuthError};
use crate::middleware::context::TenantContext;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct SummaryQuery {
    pub days: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct LogsQuery {
    pub page: Option<i64>,
    pub size: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DeleteLogsQuery {
    pub confirm: Option<bool>,
}

pub async fn get_summary(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<SummaryQuery>,
) -> Result<impl IntoResponse, AppError> {
    let days = q.days.unwrap_or(30);
    let summary = state
        .analytics_service
        .get_summary(&tenant_id, days)
        .await?;
    Ok((StatusCode::OK, Json(summary)))
}

pub async fn get_logs(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<LogsQuery>,
) -> Result<impl IntoResponse, AppError> {
    let page = q.page.unwrap_or(0);
    let size = q.size.unwrap_or(20);
    let resp = state
        .analytics_service
        .get_logs(&tenant_id, page, size)
        .await?;
    Ok((StatusCode::OK, Json(resp)))
}

pub async fn export_logs_csv(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
) -> Result<Response, AppError> {
    let csv = state.analytics_service.export_logs_csv(&tenant_id).await?;
    let date_str = Utc::now().format("%Y-%m-%d").to_string();
    let disposition = format!("attachment; filename=\"invok_execution_logs_{date_str}.csv\"");

    let mut resp = (StatusCode::OK, csv).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv;charset=UTF-8"),
    );
    if let Ok(hv) = HeaderValue::from_str(&disposition) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, hv);
    }
    Ok(resp)
}

pub async fn delete_logs(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    Query(q): Query<DeleteLogsQuery>,
) -> Response {
    if q.confirm != Some(true) {
        return AuthError::with_message(
            StatusCode::BAD_REQUEST,
            "Confirmation required",
            "This action permanently deletes ALL execution logs and cannot be undone. There is no selective deletion by design. Repeat the request with ?confirm=true to proceed.",
        )
        .into_response();
    }

    match state.analytics_service.delete_all_logs(&tenant_id).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(err) => err.into_response(),
    }
}
