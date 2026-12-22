use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const REDACTED: &str = "[REDACTED_SECRET]";

static JWT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"eyJ[a-zA-Z0-9_-]+\.[a-zA-Z0-9_-]+\.[a-zA-Z0-9_-]+").unwrap());

static PEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)-----BEGIN (?:(?:RSA|OPENSSH|DSA|EC|PGP|ENCRYPTED) )?PRIVATE KEY-----.*?-----END (?:(?:RSA|OPENSSH|DSA|EC|PGP|ENCRYPTED) )?PRIVATE KEY-----").unwrap()
});

static GENERIC_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(bearer|token|key|secret|authorization|api[\s_-]?key)([\s=:"]+)([A-Za-z0-9\-\._~\+/]{16,}=*)"#).unwrap()
});

pub fn scrub_string(input: &str) -> String {
    let step1 = JWT_RE.replace_all(input, REDACTED);
    let step2 = PEM_RE.replace_all(&step1, REDACTED);
    GENERIC_KEY_RE
        .replace_all(&step2, |caps: &regex::Captures| {
            format!("{}{}{REDACTED}", &caps[1], &caps[2])
        })
        .into_owned()
}

pub fn scrub_value(value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(scrub_string(&s)),
        Value::Array(arr) => Value::Array(arr.into_iter().map(scrub_value).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, scrub_value(v));
            }
            Value::Object(out)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scrubs_jwt_and_generic_tokens() {
        let input = json!({
            "msg": "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.sig123456",
            "nested": ["api_key=abcdef1234567890abcdef"],
            "count": 42
        });
        let scrubbed = scrub_value(input);
        assert_eq!(scrubbed["msg"], "Bearer [REDACTED_SECRET]");
        assert_eq!(scrubbed["nested"][0], "api_key=[REDACTED_SECRET]");
        assert_eq!(scrubbed["count"], 42);
    }

    #[test]
    fn scrubs_pem_key() {
        let rsa_pem = "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----";
        assert_eq!(scrub_string(rsa_pem), REDACTED);

        let pkcs8_pem = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADAN\n-----END PRIVATE KEY-----";
        assert_eq!(scrub_string(pkcs8_pem), REDACTED);

        let enc_pem =
            "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFHDBOBgkq\n-----END ENCRYPTED PRIVATE KEY-----";
        assert_eq!(scrub_string(enc_pem), REDACTED);
    }
}
