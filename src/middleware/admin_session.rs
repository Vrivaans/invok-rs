use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;

use crate::error::AuthError;
use crate::middleware::context::TenantContext;
use crate::middleware::csrf::SESSION_COOKIE_NAME;
use crate::state::AppState;

pub async fn admin_session_middleware(
    State(state): State<AppState>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    let jar = CookieJar::from_headers(req.headers());
    let session_id = jar
        .get(SESSION_COOKIE_NAME)
        .map(|c| c.value().trim().to_string())
        .filter(|s| !s.is_empty());

    let Some(sid) = session_id else {
        return AuthError::with_message(
            StatusCode::UNAUTHORIZED,
            "Not authenticated",
            "Log in with your admin credentials.",
        )
        .into_response();
    };

    let Some(admin) = state.auth_service.refresh_session_if_valid(&sid).await else {
        return AuthError::with_message(
            StatusCode::UNAUTHORIZED,
            "Not authenticated",
            "Log in with your admin credentials.",
        )
        .into_response();
    };

    if state.auth_service.is_email_verification_enforced() && !admin.email_verified {
        return AuthError::with_message(
            StatusCode::FORBIDDEN,
            "Email not verified",
            "Verify your email to use the admin console and API.",
        )
        .into_response();
    }

    req.extensions_mut().insert(TenantContext(admin.tenant_id));
    next.run(req).await
}
