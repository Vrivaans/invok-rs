use axum::extract::{ConnectInfo, Extension, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;

use crate::error::AuthError;
use crate::middleware::csrf::{API_KEY_COOKIE_NAME, SESSION_COOKIE_NAME};
use crate::services::auth::{
    AdminAuthSessionResponse, LoginFailure, LoginRequest, QuickTestError, ResendError,
    ResetPasswordError, SetupRequest, VerifyEmailError,
};
use crate::state::AppState;
use crate::util::client_ip::resolve_client_ip;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyEmailRequest {
    pub code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgotPasswordRequest {
    pub email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordRequest {
    pub token: Option<String>,
    pub new_password: Option<String>,
}

fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn build_set_cookie_header(name: &str, val: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let secure_attr = if secure { "; Secure" } else { "" };
    let raw = format!(
        "{name}={val}; HttpOnly; Path=/; Max-Age={max_age_secs}; SameSite=Lax{secure_attr}"
    );
    HeaderValue::from_str(&raw).unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub async fn get_status(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<impl IntoResponse, crate::error::AppError> {
    let sid = jar.get(SESSION_COOKIE_NAME).map(|c| c.value());
    let status = state.auth_service.get_status(sid).await?;
    Ok((StatusCode::OK, Json(status)))
}

pub async fn get_session(State(state): State<AppState>, jar: CookieJar) -> impl IntoResponse {
    let sid = jar
        .get(SESSION_COOKIE_NAME)
        .map(|c| c.value().trim().to_string())
        .filter(|s| !s.is_empty());

    let Some(sid) = sid else {
        return (
            StatusCode::OK,
            Json(AdminAuthSessionResponse {
                valid: false,
                profile: None,
            }),
        );
    };

    let Some(admin) = state.auth_service.refresh_session_if_valid(&sid).await else {
        return (
            StatusCode::OK,
            Json(AdminAuthSessionResponse {
                valid: false,
                profile: None,
            }),
        );
    };

    let profile = state.auth_service.profile_from_admin(&admin, true);
    (
        StatusCode::OK,
        Json(AdminAuthSessionResponse {
            valid: true,
            profile: Some(profile),
        }),
    )
}

pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(req): Json<SetupRequest>,
) -> Response {
    let client_ip = resolve_client_ip(
        &state.config.client_ip_mode,
        &headers,
        connect_info.map(|c| c.0 .0.ip()),
    );

    if !state.auth_service.try_acquire_register(&client_ip) {
        return AuthError::with_message(
            StatusCode::TOO_MANY_REQUESTS,
            "Rate limited",
            "Too many registration attempts from this IP. Please try again later.",
        )
        .into_response();
    }

    match state.auth_service.register(req).await {
        Ok((resp, session_id, frontend_key)) => {
            let secure = state
                .auth_service
                .should_use_secure_cookie(is_https_request(&headers));
            let session_max_age = state.config.session_timeout_minutes.max(1) * 60;
            let key_max_age = 30 * 24 * 3600;

            let mut out = (StatusCode::CREATED, Json(resp)).into_response();
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(SESSION_COOKIE_NAME, &session_id, session_max_age, secure),
            );
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(API_KEY_COOKIE_NAME, &frontend_key, key_max_age, secure),
            );
            out
        }
        Err(crate::error::AppError::BadRequest(msg)) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, msg).into_response()
        }
        Err(e) => e.into_response(),
    }
}

pub async fn quick_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Response {
    let client_ip = resolve_client_ip(
        &state.config.client_ip_mode,
        &headers,
        connect_info.map(|c| c.0 .0.ip()),
    );

    if !state.auth_service.try_acquire_quick_test(&client_ip) {
        return AuthError::with_message(
            StatusCode::TOO_MANY_REQUESTS,
            "Rate limited",
            "Sandbox limit reached for your IP (max 3 accounts per 24h). Please register or contact us.",
        )
        .into_response();
    }

    match state.auth_service.quick_test().await {
        Ok((resp, session_id, frontend_key)) => {
            let secure = state
                .auth_service
                .should_use_secure_cookie(is_https_request(&headers));
            let session_max_age = state.config.session_timeout_minutes.max(1) * 60;
            let sandbox_max_age = state.config.sandbox_ttl_hours.max(1) * 3600;

            let mut out = (StatusCode::CREATED, Json(resp)).into_response();
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(SESSION_COOKIE_NAME, &session_id, session_max_age, secure),
            );
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(API_KEY_COOKIE_NAME, &frontend_key, sandbox_max_age, secure),
            );
            out
        }
        Err(QuickTestError::CapacityFull) => AuthError::with_message(
            StatusCode::SERVICE_UNAVAILABLE,
            "Sandbox capacity full",
            "Public sandbox capacity is currently full. Please try again shortly or register an account.",
        )
        .into_response(),
        Err(QuickTestError::Internal(msg)) => {
            AuthError::with_message(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", msg)
                .into_response()
        }
    }
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    let username = req.username.as_deref().unwrap_or("");
    let password = req.password.as_deref().unwrap_or("");

    match state.auth_service.login(username, password).await {
        Ok((session_id, first_login, frontend_key)) => {
            let secure = state
                .auth_service
                .should_use_secure_cookie(is_https_request(&headers));
            let session_max_age = state.config.session_timeout_minutes.max(1) * 60;
            let key_max_age = 30 * 24 * 3600;
            let mut out = (
                StatusCode::OK,
                Json(json!({
                    "success": true,
                    "message": "Login successful.",
                    "firstLogin": first_login
                })),
            )
                .into_response();
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(SESSION_COOKIE_NAME, &session_id, session_max_age, secure),
            );
            if let Some(ref fkey) = frontend_key {
                out.headers_mut().append(
                    header::SET_COOKIE,
                    build_set_cookie_header(API_KEY_COOKIE_NAME, fkey, key_max_age, secure),
                );
            }
            out
        }
        Err(err) => login_failure_response(err),
    }
}

pub async fn request_verification_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    let username = req.username.as_deref().unwrap_or("");
    let password = req.password.as_deref().unwrap_or("");

    match state
        .auth_service
        .request_verification_email(username, password)
        .await
    {
        Ok(session_id) => {
            let secure = state
                .auth_service
                .should_use_secure_cookie(is_https_request(&headers));
            let session_max_age = state.config.session_timeout_minutes.max(1) * 60;
            let mut out = (
                StatusCode::OK,
                Json(json!({
                    "success": true,
                    "message": "A new verification code has been sent to your email."
                })),
            )
                .into_response();
            out.headers_mut().append(
                header::SET_COOKIE,
                build_set_cookie_header(SESSION_COOKIE_NAME, &session_id, session_max_age, secure),
            );
            out
        }
        Err(err) => login_failure_response(err),
    }
}

fn login_failure_response(err: LoginFailure) -> Response {
    match err {
        LoginFailure::AccountLocked(until) => {
            let mut ae = AuthError::with_message(
                StatusCode::TOO_MANY_REQUESTS,
                "Account locked",
                "Too many failed attempts. Try again later.",
            );
            ae.retry_after = Some(until.to_rfc3339());
            ae.into_response()
        }
        LoginFailure::InvalidCredentials { attempts_remaining } => {
            let mut ae = AuthError::with_message(
                StatusCode::UNAUTHORIZED,
                "Invalid credentials",
                "Wrong username or password.",
            );
            ae.attempts_remaining = Some(attempts_remaining);
            ae.into_response()
        }
        LoginFailure::SandboxExpired => AuthError::with_message(
            StatusCode::GONE,
            "Sandbox expired",
            "Your 48h Sandbox has expired. Please register or start a new sandbox.",
        )
        .into_response(),
        LoginFailure::UnverifiedAccountExpired => AuthError::with_message(
            StatusCode::GONE,
            "Verification expired",
            "The email verification period has expired. Please register again.",
        )
        .into_response(),
        LoginFailure::InvalidState(msg) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, msg).into_response()
        }
        LoginFailure::Internal(msg) => {
            AuthError::with_message(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", msg)
                .into_response()
        }
    }
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap, jar: CookieJar) -> Response {
    let sid = jar.get(SESSION_COOKIE_NAME).map(|c| c.value().to_string());
    state.auth_service.logout(sid.as_deref()).await;

    let secure = state
        .auth_service
        .should_use_secure_cookie(is_https_request(&headers));

    let mut resp = (StatusCode::OK, Json(json!({ "success": true }))).into_response();
    resp.headers_mut().append(
        header::SET_COOKIE,
        build_set_cookie_header(SESSION_COOKIE_NAME, "", 0, secure),
    );
    resp.headers_mut().append(
        header::SET_COOKIE,
        build_set_cookie_header(API_KEY_COOKIE_NAME, "", 0, secure),
    );
    resp.headers_mut()
        .insert("clear-site-data", HeaderValue::from_static("\"cookies\""));
    resp
}

pub async fn verify_email(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(req): Json<VerifyEmailRequest>,
) -> Response {
    let Some(sid) = jar
        .get(SESSION_COOKIE_NAME)
        .map(|c| c.value().trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return AuthError::error_only(StatusCode::UNAUTHORIZED, "Not authenticated.")
            .into_response();
    };

    let Some(code) = req.code.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return AuthError::error_only(StatusCode::BAD_REQUEST, "Verification code is required.")
            .into_response();
    };

    match state.auth_service.verify_email(&sid, code).await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "success": true, "message": "Email verified successfully." })),
        )
            .into_response(),
        Err(VerifyEmailError::InvalidSession) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, "Invalid session.").into_response()
        }
        Err(VerifyEmailError::VerificationPeriodExpired) => AuthError::with_message(
            StatusCode::GONE,
            "Verification expired",
            "The email verification period has expired. Please register again.",
        )
        .into_response(),
        Err(VerifyEmailError::NoActiveCode) => AuthError::error_only(
            StatusCode::BAD_REQUEST,
            "No active verification code. Request a new one.",
        )
        .into_response(),
        Err(VerifyEmailError::CodeExpired) => AuthError::with_message(
            StatusCode::GONE,
            "Code expired",
            "Your verification code has expired. Request a new one.",
        )
        .into_response(),
        Err(VerifyEmailError::InvalidCode) => AuthError::with_message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid code",
            "The code you entered is incorrect.",
        )
        .into_response(),
        Err(VerifyEmailError::Internal(msg)) => {
            AuthError::with_message(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", msg)
                .into_response()
        }
    }
}

pub async fn resend_verification(State(state): State<AppState>, jar: CookieJar) -> Response {
    let Some(sid) = jar
        .get(SESSION_COOKIE_NAME)
        .map(|c| c.value().trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return AuthError::error_only(StatusCode::UNAUTHORIZED, "Not authenticated.")
            .into_response();
    };

    match state.auth_service.resend_verification(&sid).await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "success": true, "message": "Verification email resent." })),
        )
            .into_response(),
        Err(ResendError::InvalidSession) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, "Invalid session.").into_response()
        }
        Err(ResendError::VerificationPeriodExpired) => AuthError::with_message(
            StatusCode::GONE,
            "Verification expired",
            "The email verification period has expired. Please register again.",
        )
        .into_response(),
        Err(ResendError::AlreadyVerified) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, "Email is already verified.")
                .into_response()
        }
        Err(ResendError::NoEmail) => {
            AuthError::error_only(StatusCode::BAD_REQUEST, "No email address on file.")
                .into_response()
        }
        Err(ResendError::RateLimited) => AuthError::with_message(
            StatusCode::TOO_MANY_REQUESTS,
            "Rate limited",
            "Please wait a moment before requesting a new verification code.",
        )
        .into_response(),
        Err(ResendError::Internal(msg)) => {
            AuthError::with_message(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", msg)
                .into_response()
        }
    }
}

pub async fn forgot_password(
    State(state): State<AppState>,
    Json(req): Json<ForgotPasswordRequest>,
) -> impl IntoResponse {
    if let Some(email) = req.email.as_deref() {
        state.auth_service.forgot_password(email).await;
    }
    (
        StatusCode::OK,
        Json(json!({
            "success": true,
            "message": "If an account with that email exists, a reset link has been sent."
        })),
    )
}

pub async fn reset_password(
    State(state): State<AppState>,
    Json(req): Json<ResetPasswordRequest>,
) -> Response {
    let token = req.token.as_deref().unwrap_or("");
    let new_pw = req.new_password.as_deref().unwrap_or("");

    match state.auth_service.reset_password(token, new_pw).await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({
                "success": true,
                "message": "Password updated successfully. You can now log in."
            })),
        )
            .into_response(),
        Err(ResetPasswordError::InvalidToken) => AuthError::with_message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid token",
            "Invalid or expired password reset token.",
        )
        .into_response(),
        Err(ResetPasswordError::PasswordTooShort) => AuthError::error_only(
            StatusCode::BAD_REQUEST,
            "Password must be at least 8 characters.",
        )
        .into_response(),
        Err(ResetPasswordError::TokenExpired) => AuthError::with_message(
            StatusCode::GONE,
            "Token expired",
            "Password reset link has expired. Please request a new one.",
        )
        .into_response(),
        Err(ResetPasswordError::Internal(msg)) => {
            AuthError::with_message(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", msg)
                .into_response()
        }
    }
}
