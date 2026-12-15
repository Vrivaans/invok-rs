use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use url::Url;

use crate::error::AuthError;
use crate::state::AppState;

pub async fn mcp_origin_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if !state.config.mcp_validate_origin {
        return next.run(req).await;
    }

    let path = req.uri().path();
    if path != "/mcp" && path != "/mcp/" {
        return next.run(req).await;
    }

    let Some(origin_raw) = req
        .headers()
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return next.run(req).await;
    };

    let Ok(origin_url) = Url::parse(origin_raw) else {
        return AuthError::error_only(StatusCode::FORBIDDEN, "Invalid Origin").into_response();
    };

    let origin_scheme = origin_url.scheme().to_ascii_lowercase();
    let origin_host = norm_host(origin_url.host_str().unwrap_or_default());
    let origin_port = origin_url.port_or_known_default();

    let forwarded_https = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false);

    let req_scheme = req
        .uri()
        .scheme_str()
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| {
            if forwarded_https {
                "https".to_string()
            } else {
                "http".to_string()
            }
        });

    let host_header = req
        .headers()
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let req_url_str = format!("{req_scheme}://{host_header}");
    let Ok(req_url) = Url::parse(&req_url_str) else {
        return AuthError::error_only(StatusCode::FORBIDDEN, "Invalid Origin").into_response();
    };

    let req_host = norm_host(req_url.host_str().unwrap_or_default());
    let req_port = req_url.port_or_known_default();

    if origin_scheme != req_scheme || origin_host != req_host || origin_port != req_port {
        return AuthError::error_only(StatusCode::FORBIDDEN, "Invalid Origin").into_response();
    }

    next.run(req).await
}

fn norm_host(host: &str) -> String {
    let lower = host.trim().to_ascii_lowercase();
    if lower == "127.0.0.1" {
        "localhost".to_string()
    } else {
        lower
    }
}
