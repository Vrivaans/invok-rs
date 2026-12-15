package mcp

import "invok-mcp-bridge/internal/recipe"

// BuildToolsList converts the recipe tools into MCP tool descriptors with
// JSON Schema input definitions, using the same type mapping as the Invok
// server (OpenApiService.mapParameterType).
func BuildToolsList(rec *recipe.Recipe) ToolsListResult {
	tools := make([]ToolDescriptor, 0, rec.ToolCount())
	for _, prov := range rec.Providers {
		for _, tool := range prov.Tools {
			tools = append(tools, ToolDescriptor{
				Name:        tool.Code,
				Description: tool.Description,
				InputSchema: buildInputSchema(tool),
			})
		}
	}
	return ToolsListResult{Tools: tools}
}

func buildInputSchema(tool recipe.Tool) map[string]any {
	properties := map[string]any{}
	required := []string{}

	for _, param := range tool.Parameters {
		schema := map[string]any{
			"type": mapParameterType(param.Type),
		}
		if param.Description != "" {
			schema["description"] = param.Description
		}
		if param.DefaultValue != "" {
			schema["default"] = param.DefaultValue
		}
		properties[param.Name] = schema
		if param.Required {
			required = append(required, param.Name)
		}
	}

	inputSchema := map[string]any{
		"type":       "object",
		"properties": properties,
	}
	if len(required) > 0 {
		inputSchema["required"] = required
	}
	return inputSchema
}

func mapParameterType(paramType string) string {
	switch paramType {
	case "NUMBER":
		return "number"
	case "BOOLEAN":
		return "boolean"
	case "OBJECT":
		return "object"
	case "ARRAY":
		return "array"
	default: // STRING and anything else
		return "string"
	}
}
