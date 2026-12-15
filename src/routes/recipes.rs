use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::middleware::context::{TenantContext, TokenScope};
use crate::services::execution::ToolExecuteRequest;
use crate::state::AppState;

pub async fn get_openapi_spec(
    State(state): State<AppState>,
    headers: HeaderMap,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    scope: Option<Extension<TokenScope>>,
) -> Result<impl IntoResponse, AppError> {
    let forwarded_https = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false);
    let scheme = if forwarded_https { "https" } else { "http" };

    let server_url = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .map(|h| format!("{scheme}://{h}"))
        .unwrap_or_else(|| state.config.base_url.clone());

    let spec = state
        .openapi_service
        .generate_openapi_spec(&tenant_id, scope.as_ref().map(|e| &e.0), &server_url)
        .await?;

    Ok((StatusCode::OK, Json(spec)))
}

pub async fn execute_tool(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    scope: Option<Extension<TokenScope>>,
    Path(tool_code): Path<String>,
    body: Option<Json<Map<String, Value>>>,
) -> Result<impl IntoResponse, AppError> {
    let params = body.map(|b| b.0).unwrap_or_default();
    let req = ToolExecuteRequest {
        tool_name: tool_code,
        parameters: Some(params),
        session_id: None,
    };

    let resp = state
        .execution_service
        .execute_api_tool(&tenant_id, scope.as_ref().map(|e| &e.0), req, true)
        .await?;

    if resp.success {
        Ok((StatusCode::OK, Json(resp.result.unwrap_or(Value::Null))))
    } else {
        Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "error": "Execution failed",
                "message": resp.error_message
            })),
        ))
    }
}
