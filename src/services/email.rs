use serde_json::json;
use std::sync::Arc;

use crate::config::AppConfig;

#[derive(Clone)]
pub struct ResendEmailService {
    config: Arc<AppConfig>,
    http_client: reqwest::Client,
}

impl ResendEmailService {
    pub fn new(config: Arc<AppConfig>, http_client: reqwest::Client) -> Self {
        Self {
            config,
            http_client,
        }
    }

    pub async fn send_verification_code(&self, to_email: &str, code: &str) {
        if self.config.resend_api_key.trim().is_empty() {
            tracing::warn!(
                email = %to_email,
                code = %code,
                "[DEV EMAIL] RESEND_API_KEY is not configured; verification code logged here"
            );
            return;
        }

        let html = format!(
            "<p>Your Invok verification code is: <strong>{code}</strong></p><p>This code expires in {} hours.</p>",
            self.config.email_verification_code_ttl_hours
        );

        self.send_email(to_email, "Your Invok verification code", &html)
            .await;
    }

    pub async fn send_password_reset(&self, to_email: &str, raw_token: &str) {
        let base = self.config.base_url.trim_end_matches('/');
        let reset_link = format!("{base}/reset-password?token={raw_token}");

        if self.config.resend_api_key.trim().is_empty() {
            tracing::warn!(
                email = %to_email,
                reset_link = %reset_link,
                "[DEV EMAIL] RESEND_API_KEY is not configured; password reset link logged here"
            );
            return;
        }

        let html = format!(
            "<p>Click below to reset your Invok password (valid for 30 minutes):</p><p><a href=\"{reset_link}\">{reset_link}</a></p>"
        );

        self.send_email(to_email, "Reset your Invok password", &html)
            .await;
    }

    async fn send_email(&self, to: &str, subject: &str, html: &str) {
        let payload = json!({
            "from": self.config.resend_from,
            "to": [to],
            "subject": subject,
            "html": html
        });

        let res = self
            .http_client
            .post("https://api.resend.com/emails")
            .bearer_auth(&self.config.resend_api_key)
            .json(&payload)
            .send()
            .await;

        match res {
            Ok(resp) if resp.status().is_success() => {
                tracing::info!(to = %to, subject = %subject, "Email sent via Resend");
            }
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(to = %to, status = %status, body = %body, "Resend API returned non-2xx");
            }
            Err(err) => {
                tracing::warn!(to = %to, error = %err, "Failed to send email via Resend");
            }
        }
    }
}
