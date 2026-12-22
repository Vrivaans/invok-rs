use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

static TEMPLATE_PLACEHOLDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\{\{([^{}]+)\}\}"#).unwrap());
static FALLBACK_QUOTED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""\{\{[^{}]*\}\}""#).unwrap());
static FALLBACK_BARE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[^{}]*\}\}").unwrap());

/// Interpolates `{{paramName}}` placeholders in `bodyPayloadTemplate` and cleans
/// unresolved optional placeholders from the resulting JSON payload.
///
/// Uses a single-pass scan over the template so user-supplied values containing
/// `{{`, `}}`, or `{{otherParam}}` are never re-interpreted as placeholders and
/// cannot corrupt the surrounding JSON structure.
pub fn interpolate_body_template(template: &str, params: &Map<String, Value>) -> String {
    // Use a collision-free sentinel derived from the template + params so user data
    // containing literal `{{...}}` is never stripped or corrupted during cleanup.
    let sentinel = build_sentinel(template, params);
    let mut rendered = String::with_capacity(template.len());
    let mut has_unresolved = false;
    let mut last_end = 0;

    for mat in TEMPLATE_PLACEHOLDER_RE.find_iter(template) {
        let start = mat.start();
        let end = mat.end();
        let raw_match = mat.as_str();
        let key = &raw_match[2..raw_match.len() - 2];

        rendered.push_str(&template[last_end..start]);

        let active_value = params.get(key).filter(|v| match v {
            Value::Null => false,
            Value::String(s) => !s.is_empty(),
            _ => true,
        });

        if let Some(value) = active_value {
            let replacement = match value {
                Value::String(s) => {
                    let json_str = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string());
                    json_str[1..json_str.len() - 1].to_string()
                }
                other => serde_json::to_string(other).unwrap_or_default(),
            };
            rendered.push_str(&replacement);
        } else {
            has_unresolved = true;
            let prev_is_quote = start > 0 && template.as_bytes()[start - 1] == b'"';
            let next_is_quote = end < template.len() && template.as_bytes()[end] == b'"';
            if prev_is_quote && next_is_quote {
                rendered.push_str(&sentinel);
            } else {
                rendered.push('"');
                rendered.push_str(&sentinel);
                rendered.push('"');
            }
        }
        last_end = end;
    }
    rendered.push_str(&template[last_end..]);

    if !has_unresolved {
        return rendered;
    }

    if let Ok(mut tree) = serde_json::from_str::<Value>(&rendered) {
        strip_sentinel_nodes(&mut tree, &sentinel);
        if let Ok(serialized) = serde_json::to_string(&tree) {
            return serialized;
        }
    }

    // Fallback for non-JSON templates: restore unresolved sentinels to null
    let quoted_sentinel = format!("\"{sentinel}\"");
    let step1 = rendered.replace(&quoted_sentinel, "null");
    let step2 = step1.replace(&sentinel, "null");
    let step3 = FALLBACK_QUOTED_RE.replace_all(&step2, "null");
    FALLBACK_BARE_RE.replace_all(&step3, "null").into_owned()
}

fn build_sentinel(template: &str, params: &Map<String, Value>) -> String {
    let mut counter: u64 = 0;
    loop {
        let candidate = format!("__INVOK_UNRESOLVED_PLACEHOLDER_{counter}__");
        let in_template = template.contains(&candidate);
        let in_params = params.values().any(|v| match v {
            Value::String(s) => s.contains(&candidate),
            other => other.to_string().contains(&candidate),
        });
        if !in_template && !in_params {
            return candidate;
        }
        counter += 1;
    }
}

fn strip_sentinel_nodes(node: &mut Value, sentinel: &str) {
    match node {
        Value::Object(map) => {
            let keys_to_remove: Vec<String> = map
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) if s == sentinel => Some(k.clone()),
                    _ => None,
                })
                .collect();
            for k in keys_to_remove {
                map.remove(&k);
            }
            for v in map.values_mut() {
                strip_sentinel_nodes(v, sentinel);
            }
        }
        Value::Array(arr) => {
            arr.retain(|v| !matches!(v, Value::String(s) if s == sentinel));
            for v in arr.iter_mut() {
                strip_sentinel_nodes(v, sentinel);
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

    #[test]
    fn escapes_multiline_and_control_characters_to_valid_json() {
        let tpl = r#"{"description":"{{description}}","name":"{{name}}"}"#;
        let mut params = Map::new();
        params.insert(
            "description".to_string(),
            json!("Line 1\nLine 2\r\n\t\"Quoted\" \\path\u{0008}\u{000c}"),
        );
        params.insert("name".to_string(), json!("Odoo Task"));

        let out = interpolate_body_template(tpl, &params);
        let parsed: Value = serde_json::from_str(&out).expect("must be valid JSON");
        assert_eq!(
            parsed["description"],
            "Line 1\nLine 2\r\n\t\"Quoted\" \\path\u{0008}\u{000c}"
        );
        assert_eq!(parsed["name"], "Odoo Task");
    }
}
