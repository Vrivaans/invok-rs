use serde_json::Value;

pub fn to_toon(node: &Value) -> String {
    let mut sb = String::new();
    serialize_node(node, 0, &mut sb);
    sb.trim_end().to_string()
}

fn serialize_node(node: &Value, indent: usize, sb: &mut String) {
    match node {
        Value::Null => sb.push_str("null"),
        Value::Bool(b) => sb.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => sb.push_str(&n.to_string()),
        Value::String(s) => sb.push_str(&escape_value(s)),
        Value::Object(map) => {
            if map.is_empty() {
                sb.push_str("{}");
                return;
            }
            for (key, value) in map {
                append_indent(sb, indent);
                match value {
                    Value::Array(arr) if !arr.is_empty() && is_uniform_object_array(arr) => {
                        sb.push_str(key);
                        serialize_uniform_object_array(arr, indent, sb);
                    }
                    Value::Array(arr) if !arr.is_empty() && is_primitive_array(arr) => {
                        sb.push_str(key);
                        serialize_primitive_array(arr, sb);
                    }
                    Value::Object(inner) if !inner.is_empty() => {
                        sb.push_str(key);
                        sb.push_str(":\n");
                        serialize_node(value, indent + 2, sb);
                    }
                    Value::Array(arr) if !arr.is_empty() => {
                        sb.push_str(key);
                        sb.push_str(":\n");
                        serialize_mixed_array(arr, indent + 2, sb);
                    }
                    _ => {
                        sb.push_str(key);
                        sb.push_str(": ");
                        sb.push_str(&serialize_scalar_or_empty(value));
                        sb.push('\n');
                    }
                }
            }
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                sb.push_str("[]");
                return;
            }
            if is_uniform_object_array(arr) {
                serialize_uniform_object_array(arr, indent, sb);
            } else if is_primitive_array(arr) {
                serialize_primitive_array(arr, sb);
            } else {
                serialize_mixed_array(arr, indent, sb);
            }
        }
    }
}

fn serialize_uniform_object_array(arr: &[Value], indent: usize, sb: &mut String) {
    let mut keys: Vec<String> = Vec::new();
    for item in arr {
        if let Value::Object(obj) = item {
            for k in obj.keys() {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
    }

    sb.push('[');
    sb.push_str(&arr.len().to_string());
    sb.push_str("]{");
    sb.push_str(&keys.join(","));
    sb.push_str("}:\n");

    for item in arr {
        append_indent(sb, indent + 2);
        if let Value::Object(obj) = item {
            for (idx, k) in keys.iter().enumerate() {
                if idx > 0 {
                    sb.push(',');
                }
                match obj.get(k) {
                    Some(val) => sb.push_str(&serialize_scalar_or_empty(val)),
                    None => sb.push_str("null"),
                }
            }
        }
        sb.push('\n');
    }
}

fn serialize_primitive_array(arr: &[Value], sb: &mut String) {
    sb.push('[');
    sb.push_str(&arr.len().to_string());
    sb.push_str("]: ");
    for (idx, item) in arr.iter().enumerate() {
        if idx > 0 {
            sb.push(',');
        }
        sb.push_str(&serialize_scalar_or_empty(item));
    }
    sb.push('\n');
}

fn serialize_mixed_array(arr: &[Value], indent: usize, sb: &mut String) {
    for item in arr {
        append_indent(sb, indent);
        sb.push_str("- ");
        match item {
            Value::Object(map) if !map.is_empty() => {
                sb.push('\n');
                serialize_node(item, indent + 2, sb);
            }
            Value::Array(_) => {
                sb.push('\n');
                serialize_node(item, indent + 2, sb);
            }
            _ => {
                sb.push_str(&serialize_scalar_or_empty(item));
                sb.push('\n');
            }
        }
    }
}

fn is_uniform_object_array(arr: &[Value]) -> bool {
    !arr.is_empty() && arr.iter().all(|v| v.is_object())
}

fn is_primitive_array(arr: &[Value]) -> bool {
    !arr.is_empty() && arr.iter().all(|v| !v.is_object() && !v.is_array())
}

fn serialize_scalar_or_empty(node: &Value) -> String {
    match node {
        Value::Null => "null".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => escape_value(s),
        Value::Object(m) if m.is_empty() => "{}".to_string(),
        Value::Array(a) if a.is_empty() => "[]".to_string(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_string()),
    }
}

fn escape_value(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".to_string();
    }
    let has_leading_or_trailing_ws = s.trim() != s;
    let is_keyword = matches!(s, "null" | "true" | "false");
    let has_special = s.chars().any(|c| {
        matches!(
            c,
            ',' | ':' | '[' | ']' | '{' | '}' | '-' | '\n' | '\r' | '\t' | '"' | '\\'
        )
    });

    if has_leading_or_trailing_ws || is_keyword || has_special {
        let escaped = s
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t");
        format!("\"{escaped}\"")
    } else {
        s.to_string()
    }
}

fn append_indent(sb: &mut String, indent: usize) {
    for _ in 0..indent {
        sb.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_uniform_object_array_preserving_key_order() {
        let val = json!({
            "users": [
                {"id": 1, "name": "Alice"},
                {"id": 2, "name": "Bob", "role": "admin"}
            ]
        });
        let out = to_toon(&val);
        assert_eq!(
            out,
            "users[2]{id,name,role}:\n  1,Alice,null\n  2,Bob,admin"
        );
    }

    #[test]
    fn serializes_primitive_array_and_escapes() {
        let val = json!({
            "tags": ["a", "b,c", "true"],
            "empty": {}
        });
        let out = to_toon(&val);
        assert_eq!(out, "tags[3]: a,\"b,c\",\"true\"\nempty: {}");
    }
}
