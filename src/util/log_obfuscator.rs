use serde_json::Value;

const OBFUSCATED: &str = "******";
const SENSITIVE_KEYWORDS: &[&str] = &["password", "token", "secret", "key", "auth", "credential"];

pub fn obfuscate(raw: Option<&str>) -> Option<String> {
    let text = raw?;
    if text.trim().is_empty() {
        return Some(text.to_string());
    }

    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        let sanitized = obfuscate_value(parsed);
        return serde_json::to_string(&sanitized)
            .ok()
            .or_else(|| Some(text.to_string()));
    }

    let lower = text.to_ascii_lowercase();
    if ["password=", "token=", "secret=", "key="]
        .iter()
        .any(|p| lower.contains(p))
    {
        return Some("****** (Obfuscated non-JSON strict string)".to_string());
    }

    Some(text.to_string())
}

fn obfuscate_value(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if SENSITIVE_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
                    out.insert(k, Value::String(OBFUSCATED.to_string()));
                } else {
                    out.insert(k, obfuscate_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(obfuscate_value).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obfuscates_json_and_kv_strings() {
        let json_in = r#"{"user":"alice","apiKey":"secret123","nested":{"authHeader":{"x":1}}}"#;
        let out = obfuscate(Some(json_in)).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["user"], "alice");
        assert_eq!(v["apiKey"], "******");
        assert_eq!(v["nested"]["authHeader"], "******");

        assert_eq!(
            obfuscate(Some("password=123")).unwrap(),
            "****** (Obfuscated non-JSON strict string)"
        );
        assert_eq!(obfuscate(Some("hello world")).unwrap(), "hello world");
    }
}
