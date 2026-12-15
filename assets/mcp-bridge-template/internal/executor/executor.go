// Package executor performs the actual HTTP calls against the production
// APIs described by the recipe, faithfully mirroring the request-building
// semantics of Invok's ToolExecutionService.
package executor

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"time"

	"invok-mcp-bridge/internal/recipe"
)

const maxResponseBytes = 10 << 20 // 10 MiB

var pathParamRe = regexp.MustCompile(`\{([^}]+)\}`)

type Executor struct {
	rec    *recipe.Recipe
	client *http.Client
	tokens *tokenCache
}

func New(rec *recipe.Recipe) *Executor {
	return &Executor{
		rec:    rec,
		client: &http.Client{Timeout: 60 * time.Second},
		tokens: newTokenCache(),
	}
}

// Execute runs the tool identified by toolCode with the given arguments and
// returns the raw response body of the upstream API.
func (e *Executor) Execute(toolCode string, args map[string]any) (string, error) {
	tool, prov := e.rec.FindTool(toolCode)
	if tool == nil {
		return "", fmt.Errorf("tool not found: %s", toolCode)
	}

	var dynToken string
	if prov.IsDynamicAuth {
		token, err := e.tokens.GetToken(e.client, prov)
		if err != nil {
			return "", fmt.Errorf("dynamic auth failed for provider %q: %w", prov.Name, err)
		}
		dynToken = token
	}

	body, status, err := e.doCall(tool, prov, args, dynToken)

	// Dynamic-auth retry: on 401 or invalidation keyword, refresh the token
	// once and retry, matching the gateway behaviour.
	needsRetry := prov.IsDynamicAuth && (status == http.StatusUnauthorized ||
		(err == nil && hasInvalidationKeyword(prov, body)) ||
		(err != nil && hasInvalidationKeyword(prov, err.Error())))
	if needsRetry {
		e.tokens.Invalidate(prov.ID)
		dynToken, err = e.tokens.GetToken(e.client, prov)
		if err != nil {
			return "", fmt.Errorf("dynamic auth refresh failed for provider %q: %w", prov.Name, err)
		}
		body, _, err = e.doCall(tool, prov, args, dynToken)
		if err == nil && hasInvalidationKeyword(prov, body) {
			return "", errors.New("tool execution failed even after token refresh due to invalidation keywords")
		}
	}

	if err != nil {
		return "", err
	}
	return body, nil
}

func (e *Executor) doCall(tool *recipe.Tool, prov *recipe.Provider, args map[string]any, dynToken string) (string, int, error) {
	params := normalizeArgs(args)
	primaryToken := effectiveToken(prov, dynToken)

	// API keys configured as query parameters are injected as regular params
	// so they flow into the URL building below.
	if prov.AuthenticationType == "API_KEY" && prov.APIKeyLocation == "QUERY_PARAMETER" &&
		prov.APIKeyName != "" && primaryToken != "" {
		params[prov.APIKeyName] = primaryToken
	}
	if prov.SecondaryAPIKeyName != "" && prov.SecondaryAPIKeyLocation == "QUERY_PARAMETER" {
		if secondary := prov.SecondarySecret(); secondary != "" {
			params[prov.SecondaryAPIKeyName] = secondary
		}
	}

	uriPath := buildURIWithQueryParams(tool, prov, params)
	uriPath = strings.TrimPrefix(uriPath, "/")
	base := prov.BaseURL
	var fullURL string
	if strings.HasSuffix(base, "/") {
		fullURL = base + uriPath
	} else {
		fullURL = base + "/" + uriPath
	}

	method := strings.ToUpper(tool.HTTPMethod)
	var bodyReader io.Reader
	hasBody := method != "GET" && method != "DELETE"
	if hasBody {
		bodyParams := prepareBodyParameters(tool, prov, params, primaryToken)
		if strings.TrimSpace(tool.BodyPayloadTemplate) != "" {
			bodyReader = strings.NewReader(Interpolate(tool.BodyPayloadTemplate, bodyParams))
		} else {
			encoded, err := json.Marshal(bodyParams)
			if err != nil {
				return "", 0, fmt.Errorf("failed to serialize request body: %w", err)
			}
			bodyReader = bytes.NewReader(encoded)
		}
	}

	req, err := http.NewRequest(method, fullURL, bodyReader)
	if err != nil {
		return "", 0, fmt.Errorf("failed to build request for %s: %w", fullURL, err)
	}
	if hasBody {
		req.Header.Set("Content-Type", "application/json")
	}
	applyAuthHeaders(req, prov, primaryToken)
	applyCustomHeaders(req, prov)

	resp, err := e.client.Do(req)
	if err != nil {
		return "", 0, err
	}
	defer resp.Body.Close()

	data, err := io.ReadAll(io.LimitReader(resp.Body, maxResponseBytes))
	if err != nil {
		return "", resp.StatusCode, err
	}
	body := string(data)
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return body, resp.StatusCode, fmt.Errorf("HTTP %d from %s: %s", resp.StatusCode, fullURL, truncate(body, 500))
	}
	return body, resp.StatusCode, nil
}

// normalizeArgs copies the arguments and unwraps values sent by some MCP
// clients in {"type": ..., "value": ...} envelopes.
func normalizeArgs(args map[string]any) map[string]any {
	params := make(map[string]any, len(args))
	for key, value := range args {
		if m, ok := value.(map[string]any); ok {
			if inner, has := m["value"]; has {
				params[key] = inner
				continue
			}
		}
		params[key] = value
	}
	return params
}

// buildURIWithQueryParams substitutes {param} path placeholders and appends
// the remaining parameters as a query string for GET/DELETE requests (or when
// the provider injects its API key as a query parameter).
func buildURIWithQueryParams(tool *recipe.Tool, prov *recipe.Provider, params map[string]any) string {
	remaining := make(map[string]any, len(params))
	for k, v := range params {
		remaining[k] = v
	}

	basePath := pathParamRe.ReplaceAllStringFunc(tool.EndpointPath, func(match string) string {
		name := match[1 : len(match)-1]
		if value, ok := remaining[name]; ok {
			delete(remaining, name)
			return fmt.Sprintf("%v", value)
		}
		return match
	})

	method := strings.ToUpper(tool.HTTPMethod)
	apiKeyAsQuery := prov.AuthenticationType == "API_KEY" && prov.APIKeyLocation == "QUERY_PARAMETER" &&
		prov.APIKeyName != ""
	_, remainingHasKey := remaining[prov.APIKeyName]
	shouldAppend := len(remaining) > 0 &&
		(method == "GET" || method == "DELETE" || (apiKeyAsQuery && remainingHasKey))
	if !shouldAppend {
		return basePath
	}

	var b strings.Builder
	b.WriteString(basePath)
	if strings.Contains(basePath, "?") {
		if !strings.HasSuffix(basePath, "?") && !strings.HasSuffix(basePath, "&") {
			b.WriteByte('&')
		}
	} else {
		b.WriteByte('?')
	}
	first := true
	for key, value := range remaining {
		if !first {
			b.WriteByte('&')
		}
		first = false
		b.WriteString(key)
		b.WriteByte('=')
		b.WriteString(url.QueryEscape(fmt.Sprintf("%v", value)))
	}
	return b.String()
}

// prepareBodyParameters builds the JSON body parameter map: path and
// query-auth parameters are removed, IN_BODY credentials are injected and
// ARRAY parameters sent as JSON strings are deserialized.
func prepareBodyParameters(tool *recipe.Tool, prov *recipe.Provider, params map[string]any, primaryToken string) map[string]any {
	bodyParams := make(map[string]any, len(params))
	for k, v := range params {
		bodyParams[k] = v
	}

	for _, match := range pathParamRe.FindAllStringSubmatch(tool.EndpointPath, -1) {
		delete(bodyParams, match[1])
	}

	if prov.AuthenticationType == "API_KEY" && prov.APIKeyName != "" {
		switch prov.APIKeyLocation {
		case "QUERY_PARAMETER":
			delete(bodyParams, prov.APIKeyName)
		case "IN_BODY":
			if primaryToken != "" {
				bodyParams[prov.APIKeyName] = primaryToken
			}
		}
	}
	if prov.SecondaryAPIKeyName != "" && prov.SecondaryAPIKeyLocation == "IN_BODY" {
		if secondary := prov.SecondarySecret(); secondary != "" {
			bodyParams[prov.SecondaryAPIKeyName] = secondary
		}
	}

	resolveArrayParams(tool, bodyParams)
	return bodyParams
}

// resolveArrayParams converts ARRAY parameters received as JSON strings
// (e.g. "[\"a\",\"b\"]") into real arrays.
func resolveArrayParams(tool *recipe.Tool, bodyParams map[string]any) {
	for _, param := range tool.Parameters {
		if param.Type != "ARRAY" {
			continue
		}
		value, ok := bodyParams[param.Name]
		if !ok || value == nil {
			continue
		}
		if _, isList := value.([]any); isList {
			continue
		}
		if s, isString := value.(string); isString {
			trimmed := strings.TrimSpace(s)
			if strings.HasPrefix(trimmed, "[") {
				var parsed []any
				if err := json.Unmarshal([]byte(trimmed), &parsed); err == nil {
					bodyParams[param.Name] = parsed
				}
			}
		}
	}
}

func effectiveToken(prov *recipe.Provider, dynToken string) string {
	if dynToken != "" {
		return dynToken
	}
	return prov.PrimarySecret()
}

func hasInvalidationKeyword(prov *recipe.Provider, text string) bool {
	if text == "" || strings.TrimSpace(prov.DynamicAuthInvalidationKeywords) == "" {
		return false
	}
	lower := strings.ToLower(text)
	for _, keyword := range strings.Split(strings.ToLower(prov.DynamicAuthInvalidationKeywords), ",") {
		keyword = strings.TrimSpace(keyword)
		if keyword != "" && strings.Contains(lower, keyword) {
			return true
		}
	}
	return false
}

func truncate(s string, max int) string {
	if len(s) <= max {
		return s
	}
	return s[:max] + "...(truncated)"
}
