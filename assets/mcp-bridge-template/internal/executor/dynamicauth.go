package executor

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"

	"invok-mcp-bridge/internal/recipe"
)

const tokenTTL = 5 * time.Minute

// tokenCache caches dynamic-auth tokens per provider, mirroring Invok's
// DynamicTokenManager (5 minute TTL, explicit invalidation on 401/keyword).
type tokenCache struct {
	mu      sync.Mutex
	entries map[int64]cachedToken
}

type cachedToken struct {
	token     string
	expiresAt time.Time
}

func newTokenCache() *tokenCache {
	return &tokenCache{entries: map[int64]cachedToken{}}
}

func (c *tokenCache) GetToken(client *http.Client, prov *recipe.Provider) (string, error) {
	c.mu.Lock()
	if entry, ok := c.entries[prov.ID]; ok && entry.expiresAt.After(time.Now()) {
		c.mu.Unlock()
		return entry.token, nil
	}
	c.mu.Unlock()

	token, err := fetchNewToken(client, prov)
	if err != nil {
		return "", err
	}

	c.mu.Lock()
	c.entries[prov.ID] = cachedToken{token: token, expiresAt: time.Now().Add(tokenTTL)}
	c.mu.Unlock()
	return token, nil
}

func (c *tokenCache) Invalidate(providerID int64) {
	c.mu.Lock()
	delete(c.entries, providerID)
	c.mu.Unlock()
}

func fetchNewToken(client *http.Client, prov *recipe.Provider) (string, error) {
	if prov.DynamicAuthURL == "" {
		return "", fmt.Errorf("provider %q has dynamic auth enabled but no dynamicAuthUrl", prov.Name)
	}

	payload, err := resolveDynamicPayload(prov)
	if err != nil {
		return "", err
	}

	method := http.MethodPost
	if strings.EqualFold(prov.DynamicAuthMethod, "GET") {
		method = http.MethodGet
	}

	location := prov.DynamicAuthPayloadLocation
	if location == "" {
		location = "BODY"
	}

	finalURL := prov.DynamicAuthURL
	if len(payload) > 0 && location == "QUERY_PARAMETERS" {
		var query strings.Builder
		query.WriteByte('?')
		first := true
		for key, value := range payload {
			if !first {
				query.WriteByte('&')
			}
			first = false
			query.WriteString(key)
			query.WriteByte('=')
			query.WriteString(fmt.Sprintf("%v", value))
		}
		finalURL += query.String()
	}

	var bodyReader io.Reader
	contentType := ""
	if len(payload) > 0 && location == "BODY" && method == http.MethodPost {
		if strings.EqualFold(prov.DynamicAuthPayloadType, "FORM_DATA") {
			var form strings.Builder
			first := true
			for key, value := range payload {
				if !first {
					form.WriteByte('&')
				}
				first = false
				form.WriteString(key)
				form.WriteByte('=')
				form.WriteString(fmt.Sprintf("%v", value))
			}
			bodyReader = strings.NewReader(form.String())
			contentType = "application/x-www-form-urlencoded"
		} else {
			encoded, err := json.Marshal(payload)
			if err != nil {
				return "", fmt.Errorf("failed to serialize dynamic auth payload: %w", err)
			}
			bodyReader = strings.NewReader(string(encoded))
			contentType = "application/json"
		}
	}

	req, err := http.NewRequest(method, finalURL, bodyReader)
	if err != nil {
		return "", fmt.Errorf("failed to build dynamic auth request: %w", err)
	}
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if len(payload) > 0 && location == "HEADERS" {
		for key, value := range payload {
			req.Header.Set(key, fmt.Sprintf("%v", value))
		}
	}

	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("dynamic auth request failed: %w", err)
	}
	defer resp.Body.Close()

	data, err := io.ReadAll(io.LimitReader(resp.Body, maxResponseBytes))
	if err != nil {
		return "", err
	}
	body := string(data)
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", fmt.Errorf("dynamic auth endpoint returned HTTP %d: %s", resp.StatusCode, truncate(body, 300))
	}

	return extractToken(body, prov.DynamicAuthTokenExtractionPath)
}

// resolveDynamicPayload parses the recipe payload and resolves each value,
// preferring <PREFIX>_DYN_<KEY> environment variables (the exporter masks
// all original values).
func resolveDynamicPayload(prov *recipe.Provider) (map[string]any, error) {
	if strings.TrimSpace(prov.DynamicAuthPayload) == "" {
		return nil, nil
	}
	var payload map[string]any
	if err := json.Unmarshal([]byte(prov.DynamicAuthPayload), &payload); err != nil {
		return nil, fmt.Errorf("invalid dynamicAuthPayload JSON for provider %q: %w", prov.Name, err)
	}
	for key, value := range payload {
		recipeValue := fmt.Sprintf("%v", value)
		resolved := prov.DynamicPayloadValue(key, recipeValue)
		if resolved == "" {
			return nil, fmt.Errorf("missing dynamic auth credential: set %s_DYN_%s in the environment",
				prov.EnvPrefix(), recipe.SanitizeEnvKey(key))
		}
		payload[key] = resolved
	}
	return payload, nil
}

// extractToken walks the dot-separated extraction path through the JSON
// response. An empty path means the raw response body is the token.
func extractToken(body, extractionPath string) (string, error) {
	if strings.TrimSpace(extractionPath) == "" {
		return body, nil
	}
	var root any
	if err := json.Unmarshal([]byte(body), &root); err != nil {
		return "", fmt.Errorf("dynamic auth response is not valid JSON: %w", err)
	}
	current := root
	for _, part := range strings.Split(extractionPath, ".") {
		node, ok := current.(map[string]any)
		if !ok {
			current = nil
			break
		}
		current, ok = node[part]
		if !ok {
			current = nil
			break
		}
	}
	if current == nil {
		return "", fmt.Errorf("could not extract token from auth response using path: %s", extractionPath)
	}
	if s, ok := current.(string); ok {
		return s, nil
	}
	encoded, err := json.Marshal(current)
	if err != nil {
		return "", err
	}
	return string(encoded), nil
}
