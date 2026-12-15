package executor

import (
	"net/http"

	"invok-mcp-bridge/internal/recipe"
)

// applyAuthHeaders injects header-based credentials into the request,
// mirroring ToolExecutionService.configureAuthentication: if no primary
// token is resolvable nothing is applied (including the secondary key).
func applyAuthHeaders(req *http.Request, prov *recipe.Provider, token string) {
	if prov.AuthenticationType == "" || prov.AuthenticationType == "NONE" {
		return
	}
	if token == "" {
		return
	}

	switch prov.AuthenticationType {
	case "API_KEY":
		if prov.APIKeyLocation == "HEADER" {
			headerName := prov.APIKeyName
			if headerName == "" {
				headerName = "X-API-Key"
			}
			req.Header.Set(headerName, token)
		}
		// QUERY_PARAMETER and IN_BODY locations are handled during URL/body building.
	case "BEARER_TOKEN":
		req.Header.Set("Authorization", "Bearer "+token)
	case "BASIC_AUTH":
		// The recipe credential is the already-encoded base64("user:password").
		req.Header.Set("Authorization", "Basic "+token)
	}

	if prov.SecondaryAPIKeyName != "" && prov.SecondaryAPIKeyLocation == "HEADER" {
		if secondary := prov.SecondarySecret(); secondary != "" {
			req.Header.Set(prov.SecondaryAPIKeyName, secondary)
		}
	}
}

// applyCustomHeaders sets the provider's custom headers. Values can be
// overridden per header through <PREFIX>_HEADER_<NAME> environment variables
// (useful when the original value was an encrypted secret on the Invok side).
func applyCustomHeaders(req *http.Request, prov *recipe.Provider) {
	for name, value := range prov.CustomHeaders {
		resolved := prov.HeaderValue(name, value)
		if resolved == "" {
			continue
		}
		req.Header.Set(name, resolved)
	}
}
