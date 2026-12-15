use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use serde_json::{Map, Value};
use std::sync::Arc;
use url::Url;

use crate::crypto::EncryptionService;
use crate::db::models::{
    ApiProvider, DynamicAuthMethod, DynamicAuthPayloadLocation, DynamicAuthPayloadType,
};
use crate::error::AppError;
use crate::util::ssrf::SsrfValidator;

const DEFAULT_TTL_SECS: i64 = 300;

#[derive(Debug, Clone)]
struct CachedToken {
    token: String,
    expires_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct DynamicTokenManager {
    tokens: Arc<DashMap<i64, CachedToken>>,
    http_client: reqwest::Client,
    encryption: EncryptionService,
    ssrf: Arc<SsrfValidator>,
}

impl DynamicTokenManager {
    pub fn new(
        http_client: reqwest::Client,
        encryption: EncryptionService,
        ssrf: Arc<SsrfValidator>,
    ) -> Self {
        Self {
            tokens: Arc::new(DashMap::new()),
            http_client,
            encryption,
            ssrf,
        }
    }

    pub fn invalidate_token(&self, provider_id: i64) {
        self.tokens.remove(&provider_id);
    }

    pub fn invalidate_tokens(&self, provider_ids: &[i64]) {
        for id in provider_ids {
            self.tokens.remove(id);
        }
    }

    pub async fn get_token(&self, provider: &ApiProvider) -> Result<Option<String>, AppError> {
        if !provider.is_dynamic_auth {
            return Ok(None);
        }

        let now = Utc::now();
        if let Some(entry) = self.tokens.get(&provider.id) {
            if entry.expires_at > now {
                return Ok(Some(entry.token.clone()));
            }
        }

        let token = self.fetch_new_token(provider).await?;
        self.tokens.insert(
            provider.id,
            CachedToken {
                token: token.clone(),
                expires_at: now + Duration::seconds(DEFAULT_TTL_SECS),
            },
        );

        Ok(Some(token))
    }

    pub async fn fetch_new_token(&self, provider: &ApiProvider) -> Result<String, AppError> {
        let auth_url_raw = provider
            .dynamic_auth_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::ToolExecution("Dynamic auth URL is not configured".to_string())
            })?;

        self.ssrf.validate_url(auth_url_raw).await?;

        let method = provider
            .dynamic_auth_method
            .as_deref()
            .and_then(DynamicAuthMethod::from_db)
            .unwrap_or(DynamicAuthMethod::Post);

        let payload_map = self.decrypt_payload_map(provider.dynamic_auth_payload.as_deref());
        let location = provider
            .dynamic_auth_payload_location
            .as_deref()
            .and_then(DynamicAuthPayloadLocation::from_db)
            .unwrap_or(DynamicAuthPayloadLocation::Body);
        let payload_type = provider
            .dynamic_auth_payload_type
            .as_deref()
            .and_then(DynamicAuthPayloadType::from_db)
            .unwrap_or(DynamicAuthPayloadType::Json);

        let mut target_url = Url::parse(auth_url_raw).map_err(|e| {
            AppError::ToolExecution(format!("Invalid dynamic auth URL '{auth_url_raw}': {e}"))
        })?;

        if location == DynamicAuthPayloadLocation::QueryParameters && !payload_map.is_empty() {
            let mut pairs = target_url.query_pairs_mut();
            for (k, v) in &payload_map {
                pairs.append_pair(k, &value_to_string(v));
            }
        }

        let req_method = match method {
            DynamicAuthMethod::Get => reqwest::Method::GET,
            DynamicAuthMethod::Post => reqwest::Method::POST,
        };

        let mut req_builder = self.http_client.request(req_method.clone(), target_url);

        if location == DynamicAuthPayloadLocation::Headers {
            for (k, v) in &payload_map {
                req_builder = req_builder.header(k, value_to_string(v));
            }
        } else if location == DynamicAuthPayloadLocation::Body
            && req_method == reqwest::Method::POST
        {
            match payload_type {
                DynamicAuthPayloadType::FormData => {
                    let form_pairs: Vec<(String, String)> = payload_map
                        .iter()
                        .map(|(k, v)| (k.clone(), value_to_string(v)))
                        .collect();
                    req_builder = req_builder.form(&form_pairs);
                }
                DynamicAuthPayloadType::Json => {
                    req_builder = req_builder.json(&payload_map);
                }
            }
        }

        let resp = req_builder.send().await.map_err(|e| {
            AppError::ToolExecution(format!("Dynamic auth HTTP request failed: {e}"))
        })?;

        let status = resp.status();
        let body = resp.text().await.map_err(|e| {
            AppError::ToolExecution(format!("Failed reading dynamic auth response: {e}"))
        })?;

        if !status.is_success() {
            return Err(AppError::ToolExecution(format!(
                "Dynamic auth endpoint returned HTTP {}: {}",
                status.as_u16(),
                body
            )));
        }

        extract_token(
            &body,
            provider.dynamic_auth_token_extraction_path.as_deref(),
        )
    }

    fn decrypt_payload_map(&self, raw: Option<&str>) -> Map<String, Value> {
        let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Map::new();
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
            return Map::new();
        };

        let mut out = Map::with_capacity(map.len());
        for (k, v) in map {
            match v {
                Value::String(s) if !s.trim().is_empty() => {
                    let dec = self.encryption.decrypt(&s).unwrap_or(s);
                    out.insert(k, Value::String(dec));
                }
                other => {
                    out.insert(k, other);
                }
            }
        }
        out
    }
}

pub fn extract_token(body: &str, extraction_path: Option<&str>) -> Result<String, AppError> {
    let Some(path) = extraction_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(body.to_string());
    };

    let root: Value = serde_json::from_str(body).map_err(|e| {
        AppError::ToolExecution(format!(
            "Could not parse dynamic auth JSON response for path '{path}': {e}"
        ))
    })?;

    let mut current = &root;
    for segment in path.split('.') {
        match current {
            Value::Object(map) => {
                current = map.get(segment).ok_or_else(|| {
                    AppError::ToolExecution(format!(
                        "Could not extract token from auth response using path: {path}"
                    ))
                })?;
            }
            _ => {
                return Err(AppError::ToolExecution(format!(
                    "Could not extract token from auth response using path: {path}"
                )));
            }
        }
    }

    match current {
        Value::Null => Err(AppError::ToolExecution(format!(
            "Could not extract token from auth response using path: {path}"
        ))),
        Value::String(s) => Ok(s.clone()),
        other => Ok(other.to_string()),
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn dummy_provider(url: &str) -> ApiProvider {
        ApiProvider {
            id: 42,
            tenant_id: "t1".to_string(),
            code: Some("dyn".to_string()),
            enabled: true,
            created_at: None,
            updated_at: None,
            name: Some("Dyn".to_string()),
            base_url: url.to_string(),
            authentication_type: Some("BEARER_TOKEN".to_string()),
            api_key_location: Some("HEADER".to_string()),
            api_key_name: None,
            custom_headers_json: None,
            api_key_value: None,
            is_oauth2: false,
            oauth2_client_id: None,
            oauth2_client_secret: None,
            oauth2_authorization_url: None,
            oauth2_token_url: None,
            oauth2_scopes: None,
            oauth2_redirect_uri: None,
            oauth2_refresh_token: None,
            oauth2_access_token_expires_at: None,
            oauth_preset_id: None,
            oauth_connection_config_json: None,
            is_dynamic_auth: true,
            dynamic_auth_url: Some(format!("{url}/auth")),
            dynamic_auth_method: Some("POST".to_string()),
            dynamic_auth_payload: None,
            dynamic_auth_payload_type: Some("JSON".to_string()),
            dynamic_auth_payload_location: Some("BODY".to_string()),
            dynamic_auth_token_extraction_path: Some("data.access_token".to_string()),
            dynamic_auth_invalidation_keywords: None,
            is_exportable: false,
            secondary_api_key_name: None,
            secondary_api_key_value: None,
            secondary_api_key_location: None,
        }
    }

    #[tokio::test]
    async fn fetches_caches_and_invalidates_json_token() {
        let server = MockServer::start().await;
        let enc = EncryptionService::new("test-key-1234567890", true).unwrap();
        let mut prov = dummy_provider(&server.uri());
        let enc_pass = enc.encrypt("s3cr3t").unwrap();
        prov.dynamic_auth_payload = Some(format!(r#"{{"user":"alice","pass":"{enc_pass}"}}"#));

        Mock::given(method("POST"))
            .and(path("/auth"))
            .and(body_json(
                serde_json::json!({"user": "alice", "pass": "s3cr3t"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": { "access_token": "tok_1" }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let ssrf = Arc::new(SsrfValidator::new(true, &[]));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mgr = DynamicTokenManager::new(client, enc, ssrf);

        assert_eq!(
            mgr.get_token(&prov).await.unwrap().as_deref(),
            Some("tok_1")
        );
        // Cached hit does not call server again
        assert_eq!(
            mgr.get_token(&prov).await.unwrap().as_deref(),
            Some("tok_1")
        );

        mgr.invalidate_token(prov.id);
        server.reset().await;

        Mock::given(method("POST"))
            .and(path("/auth"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": { "access_token": "tok_2" }
            })))
            .mount(&server)
            .await;

        assert_eq!(
            mgr.get_token(&prov).await.unwrap().as_deref(),
            Some("tok_2")
        );
    }

    #[tokio::test]
    async fn supports_get_with_query_params() {
        let server = MockServer::start().await;
        let enc = EncryptionService::new("test-key-1234567890", true).unwrap();
        let mut prov = dummy_provider(&server.uri());
        prov.dynamic_auth_method = Some("GET".to_string());
        prov.dynamic_auth_payload_location = Some("QUERY_PARAMETERS".to_string());
        prov.dynamic_auth_payload = Some(r#"{"grant":"token"}"#.to_string());
        prov.dynamic_auth_token_extraction_path = None;

        Mock::given(method("GET"))
            .and(path("/auth"))
            .and(query_param("grant", "token"))
            .respond_with(ResponseTemplate::new(200).set_body_string("raw-plain-token"))
            .mount(&server)
            .await;

        let ssrf = Arc::new(SsrfValidator::new(true, &[]));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mgr = DynamicTokenManager::new(client, enc, ssrf);
        assert_eq!(
            mgr.get_token(&prov).await.unwrap().as_deref(),
            Some("raw-plain-token")
        );
    }
}
