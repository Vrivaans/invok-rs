use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;

use crate::error::AuthError;
use crate::middleware::context::TenantContext;
use crate::middleware::csrf::API_KEY_COOKIE_NAME;
use crate::services::access_token::TokenValidationOutcome;
use crate::state::AppState;

pub const TOKEN_HEADER: &str = "x-invok-token";

pub async fn token_or_frontend_key_middleware(
    State(state): State<AppState>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let method = req.method();
    let jar = CookieJar::from_headers(req.headers());

    // Only GET /mcp/tools/list (frontend connectivity indicator) accepts the dynamic
    // INVOK_API_KEY cookie. POST /mcp (harness MCP Streamable HTTP), POST /mcp/tools/call,
    // and /api/v1/* (recipes/execute for n8n/intermediaries) strictly require X-Invok-Token.
    let allow_frontend_cookie = crate::security_policy::allows_frontend_api_key_cookie(
        path,
        *method == axum::http::Method::GET,
    );

    if allow_frontend_cookie {
        if let Some(cookie) = jar.get(API_KEY_COOKIE_NAME) {
            let raw_key = cookie.value().trim();
            if raw_key.is_empty() {
                return AuthError::with_message(
                    StatusCode::UNAUTHORIZED,
                    "Missing API Key",
                    "No Frontend API Key cookie found.",
                )
                .into_response();
            }

            let Some(tenant_id) = state
                .frontend_key_service
                .validate_key_and_get_tenant(raw_key)
                .await
            else {
                return AuthError::with_message(
                    StatusCode::UNAUTHORIZED,
                    "Invalid API Key",
                    "The provided Frontend API key is invalid or revoked.",
                )
                .into_response();
            };

            if !state.auth_service.tenant_may_use_bridge(&tenant_id).await {
                return AuthError::with_message(
                    StatusCode::FORBIDDEN,
                    "Email not verified",
                    "Verify your email before using the UI API. Check your inbox or the server console in development.",
                )
                .into_response();
            }

            req.extensions_mut().insert(TenantContext(tenant_id));
            return next.run(req).await;
        }
    }

    let raw_token = req
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let Some(token) = raw_token else {
        return AuthError::with_message(
            StatusCode::UNAUTHORIZED,
            "Missing authentication token",
            "Set the token in your headers (X-Invok-Token).",
        )
        .into_response();
    };

    match state
        .access_token_service
        .validate_token_detailed(&token)
        .await
    {
        TokenValidationOutcome::Valid { tenant_id, scope } => {
            if !state.auth_service.tenant_may_use_bridge(&tenant_id).await {
                return AuthError::with_message(
                    StatusCode::FORBIDDEN,
                    "Email not verified",
                    "Verify your email before using the API/bridge. Check your inbox or the server console in development.",
                )
                .into_response();
            }
            req.extensions_mut().insert(TenantContext(tenant_id));
            req.extensions_mut().insert(scope);
            next.run(req).await
        }
        TokenValidationOutcome::Expired => AuthError::with_message(
            StatusCode::UNAUTHORIZED,
            "Token expired",
            "This access token has expired. Update its expiration or generate a new token.",
        )
        .into_response(),
        TokenValidationOutcome::Invalid => AuthError::with_message(
            StatusCode::UNAUTHORIZED,
            "Invalid token",
            "Token mismatch. If you regenerated the token, update your configuration.",
        )
        .into_response(),
    }
}
