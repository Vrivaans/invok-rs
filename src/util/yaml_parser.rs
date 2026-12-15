use serde_json::{Map, Number, Value};

/// Lightweight pure-Rust YAML -> serde_json::Value parser tailored for OpenAPI/Swagger specs.
/// Supports block mappings, block sequences, nested indentation, flow `{...}`/`[...]`,
/// single/double quoted strings, literal (`|`) and folded (`>`) multiline strings, comments,
/// booleans, numbers, and nulls.
pub fn parse_yaml_to_json(input: &str) -> Result<Value, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("YAML input is empty".to_string());
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return serde_json::from_str::<Value>(trimmed)
            .map_err(|e| format!("Invalid JSON/YAML flow root: {e}"));
    }

    let raw_lines: Vec<String> = input
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();

    let mut idx = 0usize;
    skip_ignored(&raw_lines, &mut idx);
    if idx >= raw_lines.len() {
        return Ok(Value::Null);
    }

    let root_indent = line_indent(&raw_lines[idx]);
    parse_node(&raw_lines, &mut idx, root_indent)
}

fn parse_node(lines: &[String], idx: &mut usize, min_indent: usize) -> Result<Value, String> {
    skip_ignored(lines, idx);
    if *idx >= lines.len() {
        return Ok(Value::Null);
    }

    let line = &lines[*idx];
    let indent = line_indent(line);
    if indent < min_indent {
        return Ok(Value::Null);
    }

    let trimmed = strip_comment(line.trim_start());
    if trimmed == "-" || trimmed.starts_with("- ") {
        parse_sequence(lines, idx, indent)
    } else if find_mapping_colon(trimmed).is_some() {
        parse_mapping(lines, idx, indent)
    } else {
        *idx += 1;
        parse_scalar(trimmed)
    }
}

fn parse_mapping(lines: &[String], idx: &mut usize, base_indent: usize) -> Result<Value, String> {
    let mut map = Map::new();

    while *idx < lines.len() {
        skip_ignored(lines, idx);
        if *idx >= lines.len() {
            break;
        }
        let line = &lines[*idx];
        let indent = line_indent(line);
        if indent < base_indent {
            break;
        }
        if indent > base_indent {
            return Err(format!(
                "Unexpected indentation at line {}: {}",
                *idx + 1,
                line
            ));
        }

        let content = strip_comment(line.trim_start());
        if content == "-" || content.starts_with("- ") {
            break;
        }

        let Some(colon_pos) = find_mapping_colon(content) else {
            return Err(format!("Expected 'key: value' at line {}", *idx + 1));
        };

        let raw_key = content[..colon_pos].trim();
        let key = unquote_key(raw_key);
        let rest = content[colon_pos + 1..].trim();
        *idx += 1;

        let val = if rest.is_empty() {
            parse_nested_value(lines, idx, base_indent)?
        } else if rest == "|" || rest == "|-" || rest == ">" || rest == ">-" {
            let folded = rest.starts_with('>');
            let strip_final_nl = rest.ends_with('-');
            parse_block_scalar(lines, idx, base_indent, folded, strip_final_nl)
        } else if rest.starts_with('{') || rest.starts_with('[') {
            parse_flow_value(rest, lines, idx)?
        } else {
            parse_scalar(rest)?
        };

        map.insert(key, val);
    }

    Ok(Value::Object(map))
}

fn parse_sequence(lines: &[String], idx: &mut usize, base_indent: usize) -> Result<Value, String> {
    let mut arr = Vec::new();

    while *idx < lines.len() {
        skip_ignored(lines, idx);
        if *idx >= lines.len() {
            break;
        }
        let line = &lines[*idx];
        let indent = line_indent(line);
        if indent < base_indent {
            break;
        }
        if indent > base_indent {
            break;
        }

        let content = strip_comment(line.trim_start());
        if content != "-" && !content.starts_with("- ") {
            break;
        }

        let after_dash = content[1..].trim_start();
        let dash_item_indent = indent + 2;
        *idx += 1;

        if after_dash.is_empty() {
            let item = parse_nested_value(lines, idx, indent)?;
            arr.push(item);
        } else if after_dash == "|" || after_dash == "|-" || after_dash == ">" || after_dash == ">-"
        {
            let folded = after_dash.starts_with('>');
            let strip_final_nl = after_dash.ends_with('-');
            let s = parse_block_scalar(lines, idx, indent, folded, strip_final_nl);
            arr.push(s);
        } else if find_mapping_colon(after_dash).is_some()
            && !after_dash.starts_with('{')
            && !after_dash.starts_with('[')
        {
            // Inline mapping item starting on same line as `- `
            let item = parse_inline_sequence_mapping(after_dash, lines, idx, dash_item_indent)?;
            arr.push(item);
        } else if after_dash.starts_with('{') || after_dash.starts_with('[') {
            arr.push(parse_flow_value(after_dash, lines, idx)?);
        } else {
            arr.push(parse_scalar(after_dash)?);
        }
    }

    Ok(Value::Array(arr))
}

fn parse_inline_sequence_mapping(
    first_entry: &str,
    lines: &[String],
    idx: &mut usize,
    item_indent: usize,
) -> Result<Value, String> {
    let mut map = Map::new();
    let Some(colon_pos) = find_mapping_colon(first_entry) else {
        return Err(format!("Invalid inline mapping in sequence: {first_entry}"));
    };

    let key = unquote_key(first_entry[..colon_pos].trim());
    let rest = first_entry[colon_pos + 1..].trim();
    let val = if rest.is_empty() {
        parse_nested_value(lines, idx, item_indent)?
    } else if rest == "|" || rest == "|-" || rest == ">" || rest == ">-" {
        parse_block_scalar(
            lines,
            idx,
            item_indent,
            rest.starts_with('>'),
            rest.ends_with('-'),
        )
    } else if rest.starts_with('{') || rest.starts_with('[') {
        parse_flow_value(rest, lines, idx)?
    } else {
        parse_scalar(rest)?
    };
    map.insert(key, val);

    // Parse remaining keys aligned at `item_indent`
    skip_ignored(lines, idx);
    if *idx < lines.len() && line_indent(&lines[*idx]) == item_indent {
        let next_content = strip_comment(lines[*idx].trim_start());
        if find_mapping_colon(next_content).is_some() && !next_content.starts_with("- ") {
            if let Value::Object(more) = parse_mapping(lines, idx, item_indent)? {
                for (k, v) in more {
                    map.insert(k, v);
                }
            }
        }
    }

    Ok(Value::Object(map))
}

fn parse_nested_value(
    lines: &[String],
    idx: &mut usize,
    parent_indent: usize,
) -> Result<Value, String> {
    skip_ignored(lines, idx);
    if *idx >= lines.len() {
        return Ok(Value::Null);
    }
    let next_indent = line_indent(&lines[*idx]);
    let next_content = strip_comment(lines[*idx].trim_start());

    // YAML allows sequence items at same indent as parent mapping key
    if next_indent == parent_indent && (next_content == "-" || next_content.starts_with("- ")) {
        return parse_sequence(lines, idx, next_indent);
    }
    if next_indent <= parent_indent {
        return Ok(Value::Null);
    }
    parse_node(lines, idx, next_indent)
}

fn parse_block_scalar(
    lines: &[String],
    idx: &mut usize,
    parent_indent: usize,
    folded: bool,
    strip_final_nl: bool,
) -> Value {
    let mut block_indent: Option<usize> = None;
    let mut collected: Vec<String> = Vec::new();

    while *idx < lines.len() {
        let line = &lines[*idx];
        if line.trim().is_empty() {
            collected.push(String::new());
            *idx += 1;
            continue;
        }
        let indent = line_indent(line);
        if indent <= parent_indent {
            break;
        }
        let bi = *block_indent.get_or_insert(indent);
        let slice_idx = bi.min(line.len());
        collected.push(line[slice_idx..].to_string());
        *idx += 1;
    }

    while collected.last().is_some_and(|l| l.is_empty()) {
        collected.pop();
    }

    let joined = if folded {
        collected.join(" ")
    } else {
        collected.join("\n")
    };
    let out = if strip_final_nl {
        joined
    } else {
        format!("{joined}\n")
    };
    Value::String(out)
}

fn parse_flow_value(first: &str, lines: &[String], idx: &mut usize) -> Result<Value, String> {
    let mut buf = first.to_string();
    while !flow_balanced(&buf) && *idx < lines.len() {
        let next = strip_comment(lines[*idx].trim());
        buf.push(' ');
        buf.push_str(next);
        *idx += 1;
    }
    parse_flow_jsonish(&buf)
}

fn flow_balanced(s: &str) -> bool {
    let mut depth = 0i32;
    let mut in_sq = false;
    let mut in_dq = false;
    let mut prev_esc = false;
    for ch in s.chars() {
        if prev_esc {
            prev_esc = false;
            continue;
        }
        if ch == '\\' && in_dq {
            prev_esc = true;
            continue;
        }
        if ch == '\'' && !in_dq {
            in_sq = !in_sq;
        } else if ch == '"' && !in_sq {
            in_dq = !in_dq;
        } else if !in_sq && !in_dq {
            if ch == '{' || ch == '[' {
                depth += 1;
            } else if ch == '}' || ch == ']' {
                depth -= 1;
            }
        }
    }
    depth <= 0
}

fn parse_flow_jsonish(raw: &str) -> Result<Value, String> {
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        return Ok(v);
    }
    // Convert single-quoted or unquoted YAML flow items into JSON
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner.trim().is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let items = split_flow_top(inner, ',');
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let t = item.trim();
            if t.starts_with('{') || t.starts_with('[') {
                out.push(parse_flow_jsonish(t)?);
            } else {
                out.push(parse_scalar(t)?);
            }
        }
        return Ok(Value::Array(out));
    }
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner.trim().is_empty() {
            return Ok(Value::Object(Map::new()));
        }
        let pairs = split_flow_top(inner, ',');
        let mut map = Map::new();
        for pair in pairs {
            let t = pair.trim();
            if let Some(colon) = find_mapping_colon(t) {
                let k = unquote_key(t[..colon].trim());
                let vraw = t[colon + 1..].trim();
                let v = if vraw.starts_with('{') || vraw.starts_with('[') {
                    parse_flow_jsonish(vraw)?
                } else {
                    parse_scalar(vraw)?
                };
                map.insert(k, v);
            }
        }
        return Ok(Value::Object(map));
    }
    parse_scalar(trimmed)
}

fn split_flow_top(s: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_sq = false;
    let mut in_dq = false;
    let mut esc = false;

    for ch in s.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' && in_dq {
            cur.push(ch);
            esc = true;
            continue;
        }
        if ch == '\'' && !in_dq {
            in_sq = !in_sq;
        } else if ch == '"' && !in_sq {
            in_dq = !in_dq;
        } else if !in_sq && !in_dq {
            if ch == '{' || ch == '[' {
                depth += 1;
            } else if ch == '}' || ch == ']' {
                depth -= 1;
            } else if ch == sep && depth == 0 {
                parts.push(cur.clone());
                cur.clear();
                continue;
            }
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
}

fn skip_ignored(lines: &[String], idx: &mut usize) {
    while *idx < lines.len() {
        let t = lines[*idx].trim();
        if t.is_empty() || t.starts_with('#') || t == "---" || t == "..." {
            *idx += 1;
        } else {
            break;
        }
    }
}

fn line_indent(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

fn strip_comment(s: &str) -> &str {
    let mut in_sq = false;
    let mut in_dq = false;
    let mut esc = false;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if esc {
            esc = false;
            continue;
        }
        if b == b'\\' && in_dq {
            esc = true;
            continue;
        }
        if b == b'\'' && !in_dq {
            in_sq = !in_sq;
        } else if b == b'"' && !in_sq {
            in_dq = !in_dq;
        } else if b == b'#' && !in_sq && !in_dq && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return s[..i].trim_end();
        }
    }
    s.trim_end()
}

fn find_mapping_colon(s: &str) -> Option<usize> {
    let mut in_sq = false;
    let mut in_dq = false;
    let mut esc = false;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if esc {
            esc = false;
            continue;
        }
        if b == b'\\' && in_dq {
            esc = true;
            continue;
        }
        if b == b'\'' && !in_dq {
            in_sq = !in_sq;
        } else if b == b'"' && !in_sq {
            in_dq = !in_dq;
        } else if b == b':' && !in_sq && !in_dq {
            let next_is_ws_or_end = i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace();
            if next_is_ws_or_end {
                return Some(i);
            }
        }
    }
    None
}

fn unquote_key(raw: &str) -> String {
    if let Value::String(s) = parse_scalar(raw).unwrap_or(Value::String(raw.to_string())) {
        s
    } else {
        raw.to_string()
    }
}

fn parse_scalar(raw: &str) -> Result<Value, String> {
    let t = raw.trim();
    if t.is_empty() || matches!(t, "null" | "Null" | "NULL" | "~") {
        return Ok(Value::Null);
    }
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        return serde_json::from_str::<Value>(t)
            .map_err(|e| format!("Invalid quoted YAML string {t}: {e}"));
    }
    if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2 {
        let inner = &t[1..t.len() - 1];
        return Ok(Value::String(inner.replace("''", "'")));
    }
    if matches!(t, "true" | "True" | "TRUE") {
        return Ok(Value::Bool(true));
    }
    if matches!(t, "false" | "False" | "FALSE") {
        return Ok(Value::Bool(false));
    }
    if let Ok(i) = t.parse::<i64>() {
        return Ok(Value::Number(i.into()));
    }
    if let Ok(f) = t.parse::<f64>() {
        if let Some(n) = Number::from_f64(f) {
            return Ok(Value::Number(n));
        }
    }
    Ok(Value::String(t.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openapi_yaml_spec() {
        let yaml = r#"
openapi: 3.0.1
info:
  title: Pet Store # inline comment
  version: "1.0"
servers:
  - url: https://pets.example.com/v1
paths:
  /pets/{id}:
    get:
      operationId: getPet
      summary: Get pet by ID
      parameters:
        - name: id
          in: path
          required: true
          schema:
            type: integer
            default: 1
      responses:
        '200':
          description: ok
"#;
        let v = parse_yaml_to_json(yaml).unwrap();
        assert_eq!(v["info"]["title"], "Pet Store");
        assert_eq!(v["info"]["version"], "1.0");
        assert_eq!(v["servers"][0]["url"], "https://pets.example.com/v1");
        assert_eq!(
            v["paths"]["/pets/{id}"]["get"]["parameters"][0]["required"],
            true
        );
        assert_eq!(
            v["paths"]["/pets/{id}"]["get"]["parameters"][0]["schema"]["default"],
            1
        );
    }
}
