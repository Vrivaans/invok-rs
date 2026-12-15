package executor

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"invok-mcp-bridge/internal/recipe"
)

func buildRecipe(baseURL string, prov recipe.Provider) *recipe.Recipe {
	prov.BaseURL = baseURL
	return &recipe.Recipe{
		ServerName: "Test",
		Version:    "1.0.0",
		Providers:  []recipe.Provider{prov},
	}
}

func TestExecuteGetWithQueryParamsAndPathParams(t *testing.T) {
	var gotPath, gotQuery string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotPath = r.URL.Path
		gotQuery = r.URL.RawQuery
		w.Write([]byte(`{"ok":true}`))
	}))
	defer srv.Close()

	rec := buildRecipe(srv.URL, recipe.Provider{
		ID:                 1,
		Name:               "Test API",
		Code:               "test-api",
		AuthenticationType: "NONE",
		Tools: []recipe.Tool{{
			Name:         "Get item",
			Code:         "get-item",
			EndpointPath: "/items/{id}",
			HTTPMethod:   "GET",
			Parameters: []recipe.Parameter{
				{Name: "id", Type: "STRING"},
				{Name: "verbose", Type: "BOOLEAN"},
			},
		}},
	})

	exec := New(rec)
	body, err := exec.Execute("get-item", map[string]any{"id": "42", "verbose": true})
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if body != `{"ok":true}` {
		t.Errorf("unexpected body: %s", body)
	}
	if gotPath != "/items/42" {
		t.Errorf("path param not substituted, got: %s", gotPath)
	}
	if gotQuery != "verbose=true" {
		t.Errorf("expected query 'verbose=true', got: %s", gotQuery)
	}
}

func TestExecutePostWithTemplateAndApiKeyHeader(t *testing.T) {
	t.Setenv("ACME_API_KEY", "secret-123")

	var gotHeader, gotBody string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotHeader = r.Header.Get("X-Custom-Key")
		buf := new(strings.Builder)
		_, _ = readAll(buf, r)
		gotBody = buf.String()
		w.Write([]byte(`{"created":1}`))
	}))
	defer srv.Close()

	rec := buildRecipe(srv.URL, recipe.Provider{
		ID:                 2,
		Name:               "Acme",
		Code:               "acme",
		AuthenticationType: "API_KEY",
		APIKeyLocation:     "HEADER",
		APIKeyName:         "X-Custom-Key",
		APIKeyValue:        recipe.MaskedAPIKey,
		Tools: []recipe.Tool{{
			Name:                "Create",
			Code:                "acme-create",
			EndpointPath:        "/create",
			HTTPMethod:          "POST",
			BodyPayloadTemplate: `{"title": "{{title}}", "count": {{count}}}`,
			Parameters: []recipe.Parameter{
				{Name: "title", Type: "STRING", Required: true},
				{Name: "count", Type: "NUMBER"},
			},
		}},
	})

	exec := New(rec)
	_, err := exec.Execute("acme-create", map[string]any{"title": "demo", "count": float64(7)})
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotHeader != "secret-123" {
		t.Errorf("API key header not injected from env, got: %q", gotHeader)
	}
	var parsed map[string]any
	if err := json.Unmarshal([]byte(gotBody), &parsed); err != nil {
		t.Fatalf("body is not valid JSON: %v — %s", err, gotBody)
	}
	if parsed["title"] != "demo" || parsed["count"] != float64(7) {
		t.Errorf("unexpected body: %s", gotBody)
	}
}

func TestExecuteDynamicAuthFetchesAndInjectsBearer(t *testing.T) {
	t.Setenv("DYNAPI_DYN_USERNAME", "user")
	t.Setenv("DYNAPI_DYN_PASSWORD", "pass")

	var tokenRequests int
	var gotAuth string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/auth/token":
			tokenRequests++
			w.Write([]byte(`{"data":{"access_token":"dyn-token-1"}}`))
		case "/things":
			gotAuth = r.Header.Get("Authorization")
			w.Write([]byte(`{"things":[]}`))
		default:
			http.NotFound(w, r)
		}
	}))
	defer srv.Close()

	rec := buildRecipe(srv.URL, recipe.Provider{
		ID:                             3,
		Name:                           "DynAPI",
		Code:                           "dynapi",
		AuthenticationType:             "BEARER_TOKEN",
		IsDynamicAuth:                  true,
		DynamicAuthURL:                 srv.URL + "/auth/token",
		DynamicAuthMethod:              "POST",
		DynamicAuthPayloadType:         "JSON",
		DynamicAuthPayloadLocation:     "BODY",
		DynamicAuthPayload:             `{"username":"<YOUR_DYNAMIC_AUTH>","password":"<YOUR_DYNAMIC_AUTH>"}`,
		DynamicAuthTokenExtractionPath: "data.access_token",
		Tools: []recipe.Tool{{
			Name:         "List things",
			Code:         "dyn-list",
			EndpointPath: "/things",
			HTTPMethod:   "GET",
		}},
	})

	exec := New(rec)
	if _, err := exec.Execute("dyn-list", map[string]any{}); err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotAuth != "Bearer dyn-token-1" {
		t.Errorf("expected dynamic bearer token, got: %q", gotAuth)
	}

	// Second call must reuse the cached token.
	if _, err := exec.Execute("dyn-list", map[string]any{}); err != nil {
		t.Fatalf("unexpected error on second call: %v", err)
	}
	if tokenRequests != 1 {
		t.Errorf("expected 1 token fetch (cache hit on second call), got %d", tokenRequests)
	}
}

func TestExecuteUnwrapsValueEnvelopes(t *testing.T) {
	var gotQuery string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotQuery = r.URL.RawQuery
		w.Write([]byte(`{}`))
	}))
	defer srv.Close()

	rec := buildRecipe(srv.URL, recipe.Provider{
		ID:                 4,
		Name:               "Echo",
		Code:               "echo",
		AuthenticationType: "NONE",
		Tools: []recipe.Tool{{
			Name:         "Echo",
			Code:         "echo-get",
			EndpointPath: "/echo",
			HTTPMethod:   "GET",
		}},
	})

	exec := New(rec)
	args := map[string]any{"q": map[string]any{"type": "string", "value": "wrapped"}}
	if _, err := exec.Execute("echo-get", args); err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotQuery != "q=wrapped" {
		t.Errorf("expected unwrapped value in query, got: %s", gotQuery)
	}
}

func readAll(dst *strings.Builder, r *http.Request) (int64, error) {
	buf := make([]byte, 4096)
	var total int64
	for {
		n, err := r.Body.Read(buf)
		dst.Write(buf[:n])
		total += int64(n)
		if err != nil {
			return total, nil
		}
	}
}
