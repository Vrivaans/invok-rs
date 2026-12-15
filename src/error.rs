use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

/// Controller error envelope matching Java GlobalExceptionHandler / ErrorMessage.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorMessage {
    pub message: Option<String>,
    pub details: String,
    pub stack_trace: String,
    pub status: u16,
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    QuotaExceeded(String),

    #[error("{0}")]
    BadRequest(String),

    #[error("{0}")]
    Conflict(String),

    #[error("{0}")]
    DuplicateCode(String),

    #[error("{0}")]
    DataIntegrity(String),

    #[error("{0}")]
    ToolExecution(String),

    #[error("{0}")]
    SsrfBlocked(String),

    #[error("{0}")]
    Internal(String),
}

impl AppError {
    pub fn from_sqlx(err: sqlx::Error) -> Self {
        if let sqlx::Error::Database(ref db_err) = err {
            if db_err.is_unique_violation() || db_err.code().as_deref() == Some("23505") {
                return Self::DuplicateCode(
                    "El código identificador que intentas usar ya está en uso por otro proveedor o herramienta en tu cuenta.".to_string(),
                );
            }
            return Self::DataIntegrity(
                "No se pudieron guardar los cambios debido a una restricción de la base de datos."
                    .to_string(),
            );
        }
        Self::Internal(format!("Database error: {err}"))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message, details, stack_trace) = match self {
            Self::NotFound(msg) => (
                StatusCode::NOT_FOUND,
                Some(msg),
                "Recurso no encontrado",
                "ResourceNotFoundException",
            ),
            Self::QuotaExceeded(msg) => (
                StatusCode::FORBIDDEN,
                Some(msg),
                "Quota limit exceeded",
                "QuotaExceededException",
            ),
            Self::BadRequest(msg) => (
                StatusCode::BAD_REQUEST,
                Some(msg),
                "Parámetros inválidos",
                "IllegalArgumentException",
            ),
            Self::Conflict(msg) => (
                StatusCode::CONFLICT,
                Some(msg),
                "Estado de la operación inválido",
                "IllegalStateException",
            ),
            Self::DuplicateCode(msg) => (
                StatusCode::CONFLICT,
                Some(msg),
                "Ya existe un registro con ese código",
                "DataIntegrityViolationException",
            ),
            Self::DataIntegrity(msg) => (
                StatusCode::CONFLICT,
                Some(msg),
                "Ha ocurrido un error de integridad de datos",
                "DataIntegrityViolationException",
            ),
            Self::ToolExecution(msg) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some(msg),
                "Error en la ejecución de herramienta",
                "ToolExecutionException",
            ),
            Self::SsrfBlocked(msg) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some(msg),
                "Error interno del servidor",
                "SsrfBlockedException",
            ),
            Self::Internal(msg) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some(msg),
                "Error interno del servidor",
                "RuntimeException",
            ),
        };

        let body = ErrorMessage {
            message,
            details: details.to_string(),
            stack_trace: stack_trace.to_string(),
            status: status.as_u16(),
        };
        (status, Json(body)).into_response()
    }
}

/// Auth & Middleware error envelope (`{"error": ..., "message": ...}`).
#[derive(Debug)]
pub struct AuthError {
    pub status: StatusCode,
    pub error: String,
    pub message: Option<String>,
    pub retry_after: Option<String>,
    pub attempts_remaining: Option<i32>,
}

impl AuthError {
    pub fn with_message(
        status: StatusCode,
        error: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            error: error.into(),
            message: Some(message.into()),
            retry_after: None,
            attempts_remaining: None,
        }
    }

    pub fn error_only(status: StatusCode, error: impl Into<String>) -> Self {
        Self {
            status,
            error: error.into(),
            message: None,
            retry_after: None,
            attempts_remaining: None,
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let mut map = serde_json::Map::new();
        map.insert("error".to_string(), serde_json::Value::String(self.error));
        if let Some(msg) = self.message {
            map.insert("message".to_string(), serde_json::Value::String(msg));
        }
        if let Some(retry_after) = self.retry_after {
            map.insert(
                "retryAfter".to_string(),
                serde_json::Value::String(retry_after),
            );
        }
        if let Some(attempts) = self.attempts_remaining {
            map.insert(
                "attemptsRemaining".to_string(),
                serde_json::Value::Number(attempts.into()),
            );
        }
        (self.status, Json(serde_json::Value::Object(map))).into_response()
    }
}
