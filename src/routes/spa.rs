use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use std::path::{Path, PathBuf};

use crate::state::AppState;

pub async fn serve_spa(State(state): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path();

    if path.starts_with("/api/")
        || path == "/api"
        || path.starts_with("/admin/")
        || path == "/admin"
        || path.starts_with("/mcp/")
        || path == "/mcp"
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let Some(ref static_dir) = state.config.static_dir else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let Ok(base_canon) = std::fs::canonicalize(static_dir) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let rel = path.trim_start_matches('/');
    if !rel.is_empty() && !rel.ends_with('/') {
        let candidate = safe_join(&base_canon, rel);
        if let Some(file_path) = candidate {
            if let Ok(canon) = std::fs::canonicalize(&file_path) {
                if canon.starts_with(&base_canon) && canon.is_file() {
                    return serve_file(&canon, *req.method() == Method::HEAD).await;
                }
            }
        }
    }

    let index_path = base_canon.join("index.html");
    if index_path.is_file() {
        return serve_file(&index_path, *req.method() == Method::HEAD).await;
    }

    StatusCode::NOT_FOUND.into_response()
}

fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

async fn serve_file(path: &Path, head_only: bool) -> Response {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mime = content_type_for(path);
    let len = bytes.len();
    let body = if head_only {
        Body::empty()
    } else {
        Body::from(bytes)
    };

    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(hv) = HeaderValue::from_str(&len.to_string()) {
        resp.headers_mut().insert(header::CONTENT_LENGTH, hv);
    }
    resp
}

fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
