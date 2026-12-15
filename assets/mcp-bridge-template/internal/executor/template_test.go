package executor

import (
	"encoding/json"
	"reflect"
	"testing"
)

func TestInterpolateReplacesStringAndNumber(t *testing.T) {
	template := `{"message": "{{message}}", "limit": {{limit}}}`
	result := Interpolate(template, map[string]any{"message": "hola", "limit": float64(5)})

	var parsed map[string]any
	if err := json.Unmarshal([]byte(result), &parsed); err != nil {
		t.Fatalf("result is not valid JSON: %v — %s", err, result)
	}
	if parsed["message"] != "hola" {
		t.Errorf("expected message 'hola', got %v", parsed["message"])
	}
	if parsed["limit"] != float64(5) {
		t.Errorf("expected limit 5, got %v", parsed["limit"])
	}
}

func TestInterpolateEscapesStrings(t *testing.T) {
	template := `{"q": "{{q}}"}`
	result := Interpolate(template, map[string]any{"q": `say "hi" \ bye`})

	var parsed map[string]any
	if err := json.Unmarshal([]byte(result), &parsed); err != nil {
		t.Fatalf("result is not valid JSON: %v — %s", err, result)
	}
	if parsed["q"] != `say "hi" \ bye` {
		t.Errorf("unexpected escaped value: %v", parsed["q"])
	}
}

func TestInterpolateSerializesObjectsAndArrays(t *testing.T) {
	template := `{"filters": {{filters}}}`
	result := Interpolate(template, map[string]any{"filters": []any{"a", "b"}})

	var parsed map[string]any
	if err := json.Unmarshal([]byte(result), &parsed); err != nil {
		t.Fatalf("result is not valid JSON: %v — %s", err, result)
	}
	if !reflect.DeepEqual(parsed["filters"], []any{"a", "b"}) {
		t.Errorf("unexpected filters: %v", parsed["filters"])
	}
}

func TestInterpolateRemovesUnresolvedPlaceholders(t *testing.T) {
	template := `{"domain": [], "limit": {{limit}}, "name": "{{name}}"}`
	result := Interpolate(template, map[string]any{"limit": float64(3)})

	var parsed map[string]any
	if err := json.Unmarshal([]byte(result), &parsed); err != nil {
		t.Fatalf("result is not valid JSON: %v — %s", err, result)
	}
	if _, exists := parsed["name"]; exists {
		t.Errorf("unresolved placeholder 'name' should have been removed: %s", result)
	}
	if parsed["limit"] != float64(3) {
		t.Errorf("expected limit 3, got %v", parsed["limit"])
	}
}

func TestInterpolateFallbackOnNonJSONTemplate(t *testing.T) {
	template := `plain text with {{missing}} placeholder`
	result := Interpolate(template, map[string]any{})
	if result != "plain text with null placeholder" {
		t.Errorf("unexpected fallback result: %s", result)
	}
}
