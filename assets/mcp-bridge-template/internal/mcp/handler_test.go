package mcp

import (
	"encoding/json"
	"log"
	"os"
	"testing"

	"invok-mcp-bridge/internal/executor"
	"invok-mcp-bridge/internal/recipe"
)

func testHandler() *Handler {
	rec := &recipe.Recipe{
		ServerName: "Acme MCP",
		Version:    "2.0.0",
		Providers: []recipe.Provider{{
			ID:                 1,
			Name:               "Acme",
			Code:               "acme",
			BaseURL:            "https://example.invalid",
			AuthenticationType: "NONE",
			Tools: []recipe.Tool{{
				Name:        "List items",
				Code:        "acme-list",
				Description: "Lists items.",
				HTTPMethod:  "GET",
				Parameters: []recipe.Parameter{
					{Name: "limit", Type: "NUMBER", Description: "Max items", Required: true, DefaultValue: "10"},
					{Name: "tags", Type: "ARRAY"},
				},
			}},
		}},
	}
	logger := log.New(os.Stderr, "", 0)
	return NewHandler(rec, executor.New(rec), logger)
}

func handle(t *testing.T, h *Handler, raw string) map[string]any {
	t.Helper()
	out := h.Handle([]byte(raw))
	if out == nil {
		t.Fatalf("expected a response for: %s", raw)
	}
	var resp map[string]any
	if err := json.Unmarshal(out, &resp); err != nil {
		t.Fatalf("response is not valid JSON: %v", err)
	}
	return resp
}

func TestInitializeNegotiatesKnownVersion(t *testing.T) {
	h := testHandler()
	resp := handle(t, h, `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}`)
	result := resp["result"].(map[string]any)
	if result["protocolVersion"] != "2025-06-18" {
		t.Errorf("expected echoed protocol version, got %v", result["protocolVersion"])
	}
	serverInfo := result["serverInfo"].(map[string]any)
	if serverInfo["name"] != "Acme MCP" || serverInfo["version"] != "2.0.0" {
		t.Errorf("unexpected serverInfo: %v", serverInfo)
	}
}

func TestInitializeFallsBackToDefaultVersion(t *testing.T) {
	h := testHandler()
	resp := handle(t, h, `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}`)
	result := resp["result"].(map[string]any)
	if result["protocolVersion"] != DefaultProtocolVersion {
		t.Errorf("expected default protocol version, got %v", result["protocolVersion"])
	}
}

func TestToolsListExposesSchema(t *testing.T) {
	h := testHandler()
	resp := handle(t, h, `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`)
	result := resp["result"].(map[string]any)
	tools := result["tools"].([]any)
	if len(tools) != 1 {
		t.Fatalf("expected 1 tool, got %d", len(tools))
	}
	tool := tools[0].(map[string]any)
	if tool["name"] != "acme-list" {
		t.Errorf("unexpected tool name: %v", tool["name"])
	}
	schema := tool["inputSchema"].(map[string]any)
	props := schema["properties"].(map[string]any)
	limit := props["limit"].(map[string]any)
	if limit["type"] != "number" || limit["default"] != "10" {
		t.Errorf("unexpected limit schema: %v", limit)
	}
	tags := props["tags"].(map[string]any)
	if tags["type"] != "array" {
		t.Errorf("unexpected tags schema: %v", tags)
	}
	required := schema["required"].([]any)
	if len(required) != 1 || required[0] != "limit" {
		t.Errorf("unexpected required list: %v", required)
	}
}

func TestToolCallUnknownToolReturnsInvalidParams(t *testing.T) {
	h := testHandler()
	resp := handle(t, h, `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nope"}}`)
	errObj := resp["error"].(map[string]any)
	if errObj["code"] != float64(CodeInvalidParams) {
		t.Errorf("expected invalid params code, got %v", errObj["code"])
	}
}

func TestUnknownMethodReturnsMethodNotFound(t *testing.T) {
	h := testHandler()
	resp := handle(t, h, `{"jsonrpc":"2.0","id":4,"method":"resources/list"}`)
	errObj := resp["error"].(map[string]any)
	if errObj["code"] != float64(CodeMethodNotFound) {
		t.Errorf("expected method not found code, got %v", errObj["code"])
	}
}

func TestNotificationsProduceNoResponse(t *testing.T) {
	h := testHandler()
	if out := h.Handle([]byte(`{"jsonrpc":"2.0","method":"notifications/initialized"}`)); out != nil {
		t.Errorf("notification should not produce a response, got: %s", out)
	}
}
