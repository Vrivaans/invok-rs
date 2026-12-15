use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use std::collections::HashSet;
use url::Url;

use crate::error::AuthError;
use crate::state::AppState;

pub const SESSION_COOKIE_NAME: &str = "INVOK_SESSION";
pub const API_KEY_COOKIE_NAME: &str = "INVOK_API_KEY";

pub async fn csrf_origin_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if !state.config.csrf_origin_validation {
        return next.run(req).await;
    }

    let method = req.method();
    if matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    ) {
        return next.run(req).await;
    }

    let path = req.uri().path();
    if path.starts_with("/api/oauth2/callback/") {
        return next.run(req).await;
    }

    let is_admin = path.starts_with("/admin/");
    let is_cookie_mgmt = path == "/api/import"
        || path.starts_with("/api/import/")
        || path == "/api/export"
        || path.starts_with("/api/export/")
        || path == "/api/analytics"
        || path.starts_with("/api/analytics/")
        || path == "/api/keys"
        || path.starts_with("/api/keys/")
        || path.starts_with("/api/v1/memory/");

    let is_other_api = path.starts_with("/api/");

    if !is_admin && !is_cookie_mgmt {
        if !is_other_api {
            return next.run(req).await;
        }
        let jar = CookieJar::from_headers(req.headers());
        let has_cookie =
            jar.get(SESSION_COOKIE_NAME).is_some() || jar.get(API_KEY_COOKIE_NAME).is_some();
        if !has_cookie {
            return next.run(req).await;
        }
    }

    // Active CSRF check
    let mut configured_allowed = HashSet::new();
    for entry in &state.config.allowed_origins {
        if let Some(norm) = normalize_origin(entry) {
            configured_allowed.insert(norm);
        }
    }

    let mut trusted_origins = configured_allowed.clone();
    if let Some(base) = normalize_origin(&state.config.base_url) {
        trusted_origins.insert(base);
    }

    // Request's own origin from Host / X-Forwarded-Proto
    if let Some(host_hdr) = req.headers().get("host").and_then(|v| v.to_str().ok()) {
        let forwarded_https = req
            .headers()
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("https"))
            .unwrap_or(false);

        let scheme =
            req.uri()
                .scheme_str()
                .unwrap_or(if forwarded_https { "https" } else { "http" });

        if let Some(norm) = normalize_origin(&format!("{scheme}://{host_hdr}")) {
            trusted_origins.insert(norm);
        }
        if forwarded_https {
            if let Some(norm) = normalize_origin(&format!("https://{host_hdr}")) {
                trusted_origins.insert(norm);
            }
        }
    }

    let origin_header = req
        .headers()
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut normalized_origin: Option<String> = None;
    if let Some(raw_origin) = origin_header {
        let Some(norm) = normalize_origin(raw_origin) else {
            return csrf_reject("Origin validation failed.");
        };
        if !trusted_origins.contains(&norm) {
            return csrf_reject("Origin validation failed.");
        }
        normalized_origin = Some(norm);
    }

    if let Some(sec_fetch_site) = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let sfs = sec_fetch_site.to_ascii_lowercase();
        let origin_explicitly_allowed = normalized_origin
            .as_ref()
            .map(|o| configured_allowed.contains(o))
            .unwrap_or(false);

        if sfs != "same-origin" && sfs != "none" && !origin_explicitly_allowed {
            return csrf_reject("Cross-site fetch metadata rejected.");
        }
    }

    if origin_header.is_none() {
        if let Some(referer) = req
            .headers()
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let Some(norm) = normalize_origin(referer) else {
                return csrf_reject("Referer validation failed.");
            };
            if !trusted_origins.contains(&norm) {
                return csrf_reject("Referer validation failed.");
            }
        }
    }

    let mut resp = next.run(req).await;
    add_vary_header(&mut resp);
    resp
}

fn csrf_reject(message: &str) -> Response {
    let mut resp =
        AuthError::with_message(StatusCode::FORBIDDEN, "Cross-site request blocked", message)
            .into_response();
    add_vary_header(&mut resp);
    resp
}

fn add_vary_header(resp: &mut Response) {
    resp.headers_mut().insert(
        "vary",
        HeaderValue::from_static("Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site"),
    );
}

pub fn normalize_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return None;
    }

    let url = Url::parse(trimmed).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }

    let host_raw = url.host_str()?.to_ascii_lowercase();
    let host = if host_raw == "127.0.0.1" {
        "localhost".to_string()
    } else {
        host_raw
    };

    match url.port() {
        Some(p) if !((scheme == "http" && p == 80) || (scheme == "https" && p == 443)) => {
            Some(format!("{scheme}://{host}:{p}"))
        }
        _ => Some(format!("{scheme}://{host}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_origins_consistently() {
        assert_eq!(
            normalize_origin("http://127.0.0.1:8080/foo"),
            Some("http://localhost:8080".to_string())
        );
        assert_eq!(
            normalize_origin("https://Example.COM:443"),
            Some("https://example.com".to_string())
        );
        assert_eq!(normalize_origin("null"), None);
        assert_eq!(normalize_origin("ftp://example.com"), None);
    }
}
