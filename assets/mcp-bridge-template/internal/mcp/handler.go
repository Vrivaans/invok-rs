package mcp

import (
	"encoding/json"
	"log"
	"strings"

	"invok-mcp-bridge/internal/executor"
	"invok-mcp-bridge/internal/recipe"
)

// Handler dispatches MCP JSON-RPC messages, independent of transport.
type Handler struct {
	Recipe *recipe.Recipe
	Exec   *executor.Executor
	Logger *log.Logger
}

func NewHandler(rec *recipe.Recipe, exec *executor.Executor, logger *log.Logger) *Handler {
	return &Handler{Recipe: rec, Exec: exec, Logger: logger}
}

// Handle processes one raw JSON-RPC message and returns the serialized
// response, or nil when the message is a notification (no response expected).
func (h *Handler) Handle(raw []byte) []byte {
	var req Request
	if err := json.Unmarshal(raw, &req); err != nil {
		return marshalResponse(&Response{
			JSONRPC: "2.0",
			Error:   &Error{Code: CodeParseError, Message: "Parse error: invalid JSON"},
		})
	}

	if strings.HasPrefix(req.Method, "notifications/") {
		return nil
	}
	// A request without an id is a notification per JSON-RPC 2.0.
	if len(req.ID) == 0 || string(req.ID) == "null" {
		return nil
	}

	resp := h.dispatch(&req)
	resp.JSONRPC = "2.0"
	resp.ID = req.ID
	return marshalResponse(resp)
}

func (h *Handler) dispatch(req *Request) *Response {
	switch req.Method {
	case "initialize":
		return h.handleInitialize(req)
	case "ping":
		return &Response{Result: map[string]any{}}
	case "tools/list":
		return &Response{Result: BuildToolsList(h.Recipe)}
	case "tools/call":
		return h.handleToolCall(req)
	default:
		return &Response{Error: &Error{Code: CodeMethodNotFound, Message: "Method not found: " + req.Method}}
	}
}

func (h *Handler) handleInitialize(req *Request) *Response {
	negotiated := DefaultProtocolVersion
	var params InitializeParams
	if len(req.Params) > 0 {
		if err := json.Unmarshal(req.Params, &params); err == nil &&
			SupportedProtocolVersions[params.ProtocolVersion] {
			negotiated = params.ProtocolVersion
		}
	}
	return &Response{Result: InitializeResult{
		ProtocolVersion: negotiated,
		Capabilities:    map[string]any{"tools": map[string]any{}},
		ServerInfo: ServerInfo{
			Name:    h.Recipe.ServerName,
			Version: h.Recipe.Version,
		},
	}}
}

func (h *Handler) handleToolCall(req *Request) *Response {
	var params ToolCallParams
	if len(req.Params) == 0 || json.Unmarshal(req.Params, &params) != nil || params.Name == "" {
		return &Response{Error: &Error{Code: CodeInvalidParams, Message: "Invalid params: missing tool name"}}
	}

	tool, _ := h.Recipe.FindTool(params.Name)
	if tool == nil {
		return &Response{Error: &Error{Code: CodeInvalidParams, Message: "Unknown tool: " + params.Name}}
	}

	if params.Arguments == nil {
		params.Arguments = map[string]any{}
	}

	h.logf("Executing tool %s", params.Name)
	body, err := h.Exec.Execute(params.Name, params.Arguments)
	if err != nil {
		h.logf("Tool %s failed: %v", params.Name, err)
		return &Response{Result: ToolCallResult{
			Content: []ContentBlock{{Type: "text", Text: "Tool execution failed: " + err.Error()}},
			IsError: true,
		}}
	}

	h.logf("Tool %s executed successfully (%d bytes)", params.Name, len(body))
	return &Response{Result: ToolCallResult{
		Content: []ContentBlock{{Type: "text", Text: body}},
		IsError: false,
	}}
}

func (h *Handler) logf(format string, args ...any) {
	if h.Logger != nil {
		h.Logger.Printf(format, args...)
	}
}

func marshalResponse(resp *Response) []byte {
	encoded, err := json.Marshal(resp)
	if err != nil {
		fallback := `{"jsonrpc":"2.0","error":{"code":-32603,"message":"Internal error serializing response"}}`
		return []byte(fallback)
	}
	return encoded
}
