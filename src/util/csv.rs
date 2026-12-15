pub fn escape_cell(value: Option<&str>) -> String {
    let Some(s) = value else {
        return String::new();
    };
    if s.contains([',', '"', '\n', '\r']) {
        let escaped = s.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        s.to_string()
    }
}

pub fn format_row<'a>(cells: impl IntoIterator<Item = Option<&'a str>>) -> String {
    let joined: Vec<String> = cells.into_iter().map(escape_cell).collect();
    format!("{}\n", joined.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_rfc4180() {
        assert_eq!(
            format_row([Some("hello"), Some("a,b"), Some("x\"y"), None]),
            "hello,\"a,b\",\"x\"\"y\",\n"
        );
    }
}
