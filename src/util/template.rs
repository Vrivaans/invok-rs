use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

static UNQUOTED_PLACEHOLDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\{\{([^}]+)\}\}"#).unwrap());
static EXACT_PLACEHOLDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\{\{.*\}\}$").unwrap());
static FALLBACK_QUOTED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""\{\{.*?\}\}""#).unwrap());
static FALLBACK_BARE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{.*?\}\}").unwrap());

/// Interpolates `{{paramName}}` placeholders in `bodyPayloadTemplate` and cleans
/// unresolved optional placeholders from the resulting JSON payload.
pub fn interpolate_body_template(template: &str, params: &Map<String, Value>) -> String {
    let mut result = template.to_string();

    for (key, value) in params {
        if value.is_null() {
            continue;
        }
        if let Value::String(s) = value {
            if s.is_empty() {
                continue;
            }
        }

        let placeholder = format!("{{{{{key}}}}}");
        let replacement = match value {
            Value::String(s) => s.replace('\\', "\\\\").replace('"', "\\\""),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        result = result.replace(&placeholder, &replacement);
    }

    if result.contains("{{") && result.contains("}}") {
        result = clean_unresolved_placeholders(&result);
    }

    result
}

fn clean_unresolved_placeholders(raw: &str) -> String {
    // Quote unquoted placeholders before parsing as JSON (without lookbehind, scan char by char)
    let quoted = quote_unquoted_placeholders(raw);
    if let Ok(mut tree) = serde_json::from_str::<Value>(&quoted) {
        strip_placeholder_nodes(&mut tree);
        if let Ok(serialized) = serde_json::to_string(&tree) {
            return serialized;
        }
    }

    let step1 = FALLBACK_QUOTED_RE.replace_all(raw, "null");
    FALLBACK_BARE_RE.replace_all(&step1, "null").into_owned()
}

fn quote_unquoted_placeholders(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0;

    for mat in UNQUOTED_PLACEHOLDER_RE.find_iter(input) {
        let start = mat.start();
        let end = mat.end();
        out.push_str(&input[last_end..start]);

        let prev_is_quote = start > 0 && input.as_bytes()[start - 1] == b'"';
        let next_is_quote = end < input.len() && input.as_bytes()[end] == b'"';

        if prev_is_quote && next_is_quote {
            out.push_str(mat.as_str());
        } else {
            out.push('"');
            out.push_str(mat.as_str());
            out.push('"');
        }
        last_end = end;
    }
    out.push_str(&input[last_end..]);
    out
}

fn strip_placeholder_nodes(node: &mut Value) {
    match node {
        Value::Object(map) => {
            let keys_to_remove: Vec<String> = map
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) if EXACT_PLACEHOLDER_RE.is_match(s) => Some(k.clone()),
                    _ => None,
                })
                .collect();
            for k in keys_to_remove {
                map.remove(&k);
            }
            for v in map.values_mut() {
                strip_placeholder_nodes(v);
            }
        }
        Value::Array(arr) => {
            arr.retain(|v| !matches!(v, Value::String(s) if EXACT_PLACEHOLDER_RE.is_match(s)));
            for v in arr.iter_mut() {
                strip_placeholder_nodes(v);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interpolates_and_removes_unresolved_optional_keys() {
        let tpl = r#"{"title":"{{title}}","count":{{count}},"opt":"{{opt}}","optNum":{{optNum}},"items":["{{keep}}","{{drop}}"]}"#;
        let mut params = Map::new();
        params.insert("title".to_string(), json!("Hello \"World\""));
        params.insert("count".to_string(), json!(5));
        params.insert("keep".to_string(), json!("ok"));
        params.insert("opt".to_string(), json!(""));

        let out = interpolate_body_template(tpl, &params);
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["title"], "Hello \"World\"");
        assert_eq!(parsed["count"], 5);
        assert!(parsed.get("opt").is_none());
        assert!(parsed.get("optNum").is_none());
        assert_eq!(parsed["items"], json!(["ok"]));
    }
}
