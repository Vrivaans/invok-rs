use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::error::AppError;
use crate::middleware::context::{TenantContext, TokenScope};
use crate::services::mcp_rpc::{error_envelope, RpcDispatchOutcome, SUPPORTED_PROTOCOL_VERSIONS};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct LegacyToolCallParams {
    pub name: Option<String>,
    pub arguments: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
pub struct LegacyToolCallRequest {
    pub jsonrpc: Option<String>,
    pub method: Option<String>,
    pub params: Option<LegacyToolCallParams>,
    pub id: Option<String>,
}

pub async fn post_json_rpc(
    State(state): State<AppState>,
    headers: HeaderMap,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    scope: Option<Extension<TokenScope>>,
    body: String,
) -> Response {
    if let Some(proto) = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !SUPPORTED_PROTOCOL_VERSIONS.contains(&proto) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": "Unsupported MCP-Protocol-Version",
                    "message": "Use one of: 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05"
                })),
            )
                .into_response();
        }
    }

    let Ok(root) = serde_json::from_str::<Value>(&body) else {
        return (
            StatusCode::OK,
            Json(error_envelope(Value::Null, -32700, "Parse error")),
        )
            .into_response();
    };

    match state
        .mcp_rpc_service
        .dispatch(&tenant_id, scope.as_ref().map(|e| &e.0), &root)
        .await
    {
        RpcDispatchOutcome::AcceptedNotification => StatusCode::ACCEPTED.into_response(),
        RpcDispatchOutcome::JsonRpcEnvelope(env) => (StatusCode::OK, Json(env)).into_response(),
    }
}

pub async fn get_mcp_method_not_allowed() -> impl IntoResponse {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({ "error": "GET SSE not enabled; use POST with JSON-RPC" })),
    )
}

pub async fn delete_mcp_method_not_allowed() -> impl IntoResponse {
    StatusCode::METHOD_NOT_ALLOWED
}

pub async fn legacy_tools_list(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    scope: Option<Extension<TokenScope>>,
) -> impl IntoResponse {
    let payload = state
        .mcp_rpc_service
        .list_tools_payload(&tenant_id, scope.as_ref().map(|e| &e.0))
        .await;
    (
        StatusCode::OK,
        Json(json!({
            "jsonrpc": "2.0",
            "result": payload
        })),
    )
}

pub async fn legacy_tools_call(
    State(state): State<AppState>,
    Extension(TenantContext(tenant_id)): Extension<TenantContext>,
    scope: Option<Extension<TokenScope>>,
    Json(req): Json<LegacyToolCallRequest>,
) -> impl IntoResponse {
    let id_val = req.id.map(Value::String).unwrap_or(Value::Null);
    let Some(params) = req.params else {
        return (
            StatusCode::OK,
            Json(error_envelope(
                id_val,
                -32602,
                "Invalid params: missing required parameters",
            )),
        );
    };

    let Some(name) = params
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
    else {
        return (
            StatusCode::OK,
            Json(error_envelope(
                id_val,
                -32602,
                "Invalid params: missing required parameters",
            )),
        );
    };

    let args = params.arguments.unwrap_or_default();

    match state
        .mcp_rpc_service
        .call_tool_direct(&tenant_id, scope.as_ref().map(|e| &e.0), &name, args)
        .await
    {
        Ok(res) => (
            StatusCode::OK,
            Json(json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "result": res
            })),
        ),
        Err(AppError::QuotaExceeded(msg)) => {
            (StatusCode::OK, Json(error_envelope(id_val, -32029, &msg)))
        }
        Err(AppError::BadRequest(msg)) => (
            StatusCode::OK,
            Json(error_envelope(
                id_val,
                -32602,
                &format!("Invalid params: {msg}"),
            )),
        ),
        Err(err) => (
            StatusCode::OK,
            Json(error_envelope(
                id_val,
                -32603,
                &format!("Internal error: {err}"),
            )),
        ),
    }
}
