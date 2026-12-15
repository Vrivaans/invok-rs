use axum::body::Body;
use axum::http::{HeaderName, HeaderValue, Request};
use axum::middleware::Next;
use axum::response::Response;
use std::time::Instant;
use tracing::Instrument;
use uuid::Uuid;

pub static X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

pub async fn request_id_middleware(mut req: Request<Body>, next: Next) -> Response {
    let req_id = req
        .headers()
        .get(&X_REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        req.headers_mut().insert(X_REQUEST_ID.clone(), hv);
    }

    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let started = Instant::now();

    let span = tracing::info_span!(
        "http_request",
        request_id = %req_id,
        method = %method,
        path = %path
    );

    let mut response = next.run(req).instrument(span.clone()).await;

    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        response.headers_mut().insert(X_REQUEST_ID.clone(), hv);
    }

    let status = response.status().as_u16();
    let latency_ms = started.elapsed().as_millis() as u64;

    tracing::info!(
        parent: &span,
        status = status,
        latency_ms = latency_ms,
        "HTTP request completed"
    );

    response
}
