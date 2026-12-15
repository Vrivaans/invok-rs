use std::collections::HashSet;

use crate::db::models::HttpMethod;

#[derive(Debug, Clone)]
pub struct TenantContext(pub String);

#[derive(Debug, Clone)]
pub struct TokenScope {
    pub token_id: i64,
    pub token_name: String,
    pub admin: bool,
    pub read_only: bool,
    pub allowed_tool_codes: HashSet<String>,
}

impl TokenScope {
    pub fn allows_api_tool(&self, tool_code: &str, http_method: Option<&str>) -> bool {
        if self.admin {
            return true;
        }
        if self.read_only {
            let is_get = http_method
                .and_then(HttpMethod::from_db)
                .map(|m| m == HttpMethod::Get)
                .unwrap_or(false);
            if !is_get {
                return false;
            }
        }
        if !self.allowed_tool_codes.is_empty() {
            return self.allowed_tool_codes.contains(tool_code);
        }
        true
    }

    pub fn allows_system_tool(&self, _tool_code: &str) -> bool {
        self.admin
    }
}

pub fn scope_allows_api_tool(
    scope: Option<&TokenScope>,
    tool_code: &str,
    http_method: Option<&str>,
) -> bool {
    match scope {
        None => true,
        Some(s) => s.allows_api_tool(tool_code, http_method),
    }
}

pub fn scope_allows_system_tool(scope: Option<&TokenScope>, tool_code: &str) -> bool {
    match scope {
        None => true,
        Some(s) => s.allows_system_tool(tool_code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_allows_everything() {
        let scope = TokenScope {
            token_id: 1,
            token_name: "Admin".to_string(),
            admin: true,
            read_only: true,
            allowed_tool_codes: HashSet::from(["only_one".to_string()]),
        };
        assert!(scope.allows_api_tool("other", Some("POST")));
        assert!(scope.allows_system_tool("invok_guide"));
    }

    #[test]
    fn non_admin_respects_readonly_and_allowed_codes() {
        let scope = TokenScope {
            token_id: 2,
            token_name: "RO".to_string(),
            admin: false,
            read_only: true,
            allowed_tool_codes: HashSet::from(["t_get".to_string(), "t_post".to_string()]),
        };
        assert!(scope.allows_api_tool("t_get", Some("GET")));
        assert!(!scope.allows_api_tool("t_post", Some("POST")));
        assert!(!scope.allows_api_tool("other_get", Some("GET")));
        assert!(!scope.allows_system_tool("invok_guide"));
    }
}
