use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;

use crate::services::guide;

#[derive(Debug, Deserialize)]
pub struct GuideQuery {
    pub lang: Option<String>,
}

pub async fn get_guide(Query(q): Query<GuideQuery>) -> impl IntoResponse {
    let lang = q.lang.as_deref().unwrap_or("es");
    (StatusCode::OK, Json(guide::build_guide(None, None, lang)))
}
