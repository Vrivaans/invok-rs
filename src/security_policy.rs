use crate::db::models::HttpMethod;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteClass {
    AdminManagement,
    ApiV1Intermediary,
    McpStreamableHttp,
    McpLegacyList,
    McpLegacyCall,
    Public,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    None,
    AdminSessionCookie,
    FrontendApiKeyCookie,
    InvokPatToken,
}

/// Evaluates whether a given credential kind is permitted on a route class and HTTP method.
///
/// Security invariants:
/// - `AdminManagement` (`/admin/*`, `/api/keys*`, `/api/import*`, `/api/export/*`) accepts only `AdminSessionCookie`.
/// - `ApiV1Intermediary` (`/api/v1/*`), `McpStreamableHttp` (`POST /mcp`), and `McpLegacyCall` (`POST /mcp/tools/call`)
///   strictly require `InvokPatToken`.
/// - `McpLegacyList` (`GET /mcp/tools/list`) accepts `FrontendApiKeyCookie` (for UI status checks) or `InvokPatToken`.
pub fn evaluate_route_credential(
    route: RouteClass,
    method: HttpMethod,
    cred: CredentialKind,
) -> bool {
    match route {
        RouteClass::Public => true,
        RouteClass::AdminManagement => cred == CredentialKind::AdminSessionCookie,
        RouteClass::ApiV1Intermediary
        | RouteClass::McpStreamableHttp
        | RouteClass::McpLegacyCall => cred == CredentialKind::InvokPatToken,
        RouteClass::McpLegacyList => {
            if method == HttpMethod::Get {
                matches!(
                    cred,
                    CredentialKind::FrontendApiKeyCookie | CredentialKind::InvokPatToken
                )
            } else {
                false
            }
        }
    }
}

/// Only `GET /mcp/tools/list` (frontend connectivity indicator) accepts the dynamic
/// `INVOK_API_KEY` cookie.
pub fn allows_frontend_api_key_cookie(path: &str, is_get: bool) -> bool {
    path == "/mcp/tools/list" && is_get
}

/// Pure decision function for whether an access token scope may invoke an API tool.
pub fn allows_api_tool_decision(
    is_admin: bool,
    read_only: bool,
    http_method: Option<HttpMethod>,
    has_allowlist: bool,
    code_in_allowlist: bool,
) -> bool {
    if is_admin {
        return true;
    }
    if read_only && http_method != Some(HttpMethod::Get) {
        return false;
    }
    if has_allowlist {
        return code_in_allowlist;
    }
    true
}

/// Strict fail-closed gate for `invok_import_recipe`.
/// All three conditions must hold: an explicit token scope exists, the token is Admin,
/// and the account administrator has enabled `allow_llm_import` in the UI.
pub fn allows_import_recipe_execution(
    has_scope: bool,
    is_admin_token: bool,
    account_allow_llm_import: bool,
) -> bool {
    has_scope && is_admin_token && account_allow_llm_import
}

/// Overflow-safe quota check.
/// A non-positive `limit` (`<= 0`) means unlimited (self-hosted default).
pub fn check_quota_within_limit(current: i64, additional: i64, limit: i64) -> bool {
    if limit <= 0 {
        return true;
    }
    if current < 0 || additional < 0 {
        return false;
    }
    match current.checked_add(additional) {
        Some(total) => total <= limit,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ROUTES: [RouteClass; 6] = [
        RouteClass::AdminManagement,
        RouteClass::ApiV1Intermediary,
        RouteClass::McpStreamableHttp,
        RouteClass::McpLegacyList,
        RouteClass::McpLegacyCall,
        RouteClass::Public,
    ];
    const ALL_METHODS: [HttpMethod; 8] = [
        HttpMethod::Get,
        HttpMethod::Post,
        HttpMethod::Put,
        HttpMethod::Delete,
        HttpMethod::Patch,
        HttpMethod::Head,
        HttpMethod::Options,
        HttpMethod::Trace,
    ];
    const ALL_CREDS: [CredentialKind; 4] = [
        CredentialKind::None,
        CredentialKind::AdminSessionCookie,
        CredentialKind::FrontendApiKeyCookie,
        CredentialKind::InvokPatToken,
    ];

    #[test]
    fn route_credential_isolation_holds_exhaustively() {
        for route in ALL_ROUTES {
            for method in ALL_METHODS {
                for cred in ALL_CREDS {
                    let allowed = evaluate_route_credential(route, method, cred);
                    if cred == CredentialKind::FrontendApiKeyCookie && route != RouteClass::Public {
                        assert_eq!(
                            allowed,
                            route == RouteClass::McpLegacyList && method == HttpMethod::Get
                        );
                    }
                    if route == RouteClass::AdminManagement {
                        assert_eq!(allowed, cred == CredentialKind::AdminSessionCookie);
                    }
                    if matches!(
                        route,
                        RouteClass::ApiV1Intermediary
                            | RouteClass::McpStreamableHttp
                            | RouteClass::McpLegacyCall
                    ) {
                        assert_eq!(allowed, cred == CredentialKind::InvokPatToken);
                    }
                }
            }
        }
        assert!(allows_frontend_api_key_cookie("/mcp/tools/list", true));
        assert!(!allows_frontend_api_key_cookie("/mcp/tools/list", false));
        assert!(!allows_frontend_api_key_cookie("/mcp", false));
        assert!(!allows_frontend_api_key_cookie(
            "/api/v1/execute/foo",
            false
        ));
        assert!(!allows_frontend_api_key_cookie(
            "/api/v1/recipes/openapi.json",
            true
        ));
    }

    #[test]
    fn import_recipe_is_strictly_fail_closed() {
        for has_scope in [false, true] {
            for is_admin in [false, true] {
                for enabled in [false, true] {
                    let allowed = allows_import_recipe_execution(has_scope, is_admin, enabled);
                    assert_eq!(allowed, has_scope && is_admin && enabled);
                }
            }
        }
    }

    #[test]
    fn token_scope_and_quota_decisions_hold() {
        assert!(!allows_api_tool_decision(
            false,
            true,
            Some(HttpMethod::Post),
            false,
            true
        ));
        assert!(!allows_api_tool_decision(false, true, None, false, true));
        assert!(allows_api_tool_decision(
            false,
            true,
            Some(HttpMethod::Get),
            true,
            true
        ));
        assert!(!allows_api_tool_decision(
            false,
            true,
            Some(HttpMethod::Get),
            true,
            false
        ));
        assert!(allows_api_tool_decision(
            true,
            true,
            Some(HttpMethod::Delete),
            true,
            false
        ));

        assert!(check_quota_within_limit(999, 100, 0));
        assert!(check_quota_within_limit(2, 1, 3));
        assert!(!check_quota_within_limit(2, 2, 3));
        assert!(!check_quota_within_limit(i64::MAX, 1, i64::MAX));
        assert!(!check_quota_within_limit(-1, 1, 5));
        assert!(!check_quota_within_limit(1, -1, 5));
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    fn any_route() -> RouteClass {
        match kani::any::<u8>() % 6 {
            0 => RouteClass::AdminManagement,
            1 => RouteClass::ApiV1Intermediary,
            2 => RouteClass::McpStreamableHttp,
            3 => RouteClass::McpLegacyList,
            4 => RouteClass::McpLegacyCall,
            _ => RouteClass::Public,
        }
    }

    fn any_method() -> HttpMethod {
        match kani::any::<u8>() % 8 {
            0 => HttpMethod::Get,
            1 => HttpMethod::Post,
            2 => HttpMethod::Put,
            3 => HttpMethod::Delete,
            4 => HttpMethod::Patch,
            5 => HttpMethod::Head,
            6 => HttpMethod::Options,
            _ => HttpMethod::Trace,
        }
    }

    fn any_credential() -> CredentialKind {
        match kani::any::<u8>() % 4 {
            0 => CredentialKind::None,
            1 => CredentialKind::AdminSessionCookie,
            2 => CredentialKind::FrontendApiKeyCookie,
            _ => CredentialKind::InvokPatToken,
        }
    }

    #[kani::proof]
    fn proof_auth_route_credential_isolation() {
        let route = any_route();
        let method = any_method();
        let cred = any_credential();

        let allowed = evaluate_route_credential(route, method, cred);

        if route == RouteClass::AdminManagement {
            assert_eq!(allowed, cred == CredentialKind::AdminSessionCookie);
        }
        if route == RouteClass::ApiV1Intermediary
            || route == RouteClass::McpStreamableHttp
            || route == RouteClass::McpLegacyCall
        {
            assert_eq!(allowed, cred == CredentialKind::InvokPatToken);
        }
        if cred == CredentialKind::FrontendApiKeyCookie && route != RouteClass::Public {
            assert!(route == RouteClass::McpLegacyList && method == HttpMethod::Get || !allowed);
        }
        if cred == CredentialKind::None && route != RouteClass::Public {
            assert!(!allowed);
        }
    }

    #[kani::proof]
    fn proof_token_scope_readonly_and_allowlist() {
        let is_admin: bool = kani::any();
        let read_only: bool = kani::any();
        let has_method: bool = kani::any();
        let http_method = if has_method { Some(any_method()) } else { None };
        let has_allowlist: bool = kani::any();
        let code_in_allowlist: bool = kani::any();

        let allowed = allows_api_tool_decision(
            is_admin,
            read_only,
            http_method,
            has_allowlist,
            code_in_allowlist,
        );

        if is_admin {
            assert!(allowed);
        } else {
            if read_only && http_method != Some(HttpMethod::Get) {
                assert!(!allowed);
            }
            if has_allowlist && !code_in_allowlist {
                assert!(!allowed);
            }
        }
    }

    #[kani::proof]
    fn proof_import_recipe_fail_closed() {
        let has_scope: bool = kani::any();
        let is_admin_token: bool = kani::any();
        let account_allow_llm_import: bool = kani::any();

        let allowed =
            allows_import_recipe_execution(has_scope, is_admin_token, account_allow_llm_import);

        if !has_scope || !is_admin_token || !account_allow_llm_import {
            assert!(!allowed);
        } else {
            assert!(allowed);
        }
    }

    #[kani::proof]
    fn proof_quota_no_overflow_bypass() {
        let current: i64 = kani::any();
        let additional: i64 = kani::any();
        let limit: i64 = kani::any();

        let allowed = check_quota_within_limit(current, additional, limit);

        if limit <= 0 {
            assert!(allowed);
        } else if current < 0 || additional < 0 {
            assert!(!allowed);
        } else {
            match current.checked_add(additional) {
                Some(total) => assert_eq!(allowed, total <= limit),
                None => assert!(!allowed),
            }
        }
    }
}
