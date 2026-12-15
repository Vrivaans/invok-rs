package executor

import (
	"encoding/json"
	"fmt"
	"regexp"
	"strings"
)

var (
	placeholderRe = regexp.MustCompile(`\{\{[^}]+\}\}`)
	unresolvedRe  = regexp.MustCompile(`^\{\{.*\}\}$`)
	quotedPhRe    = regexp.MustCompile(`"\{\{[^}]*\}\}"`)
)

// Interpolate replaces {{param}} placeholders inside a body payload template
// with the provided values, then strips any placeholders left unresolved
// (optional parameters the caller did not send). Mirrors the behaviour of
// Invok's ToolExecutionService.interpolateTemplate.
func Interpolate(template string, params map[string]any) string {
	result := template
	for key, value := range params {
		placeholder := "{{" + key + "}}"
		if !strings.Contains(result, placeholder) {
			continue
		}
		result = strings.ReplaceAll(result, placeholder, jsonReplacement(value))
	}

	if strings.Contains(result, "{{") && strings.Contains(result, "}}") {
		result = cleanUnresolved(result)
	}
	return result
}

// jsonReplacement renders a parameter value so it can be spliced into a JSON
// template. Strings are escaped (without surrounding quotes, since templates
// usually already quote string placeholders); everything else is serialized
// as JSON.
func jsonReplacement(value any) string {
	if value == nil {
		return ""
	}
	if s, ok := value.(string); ok {
		encoded, err := json.Marshal(s)
		if err != nil {
			return s
		}
		return string(encoded[1 : len(encoded)-1])
	}
	encoded, err := json.Marshal(value)
	if err != nil {
		return fmt.Sprintf("%v", value)
	}
	return string(encoded)
}

// cleanUnresolved removes leftover placeholders. It first quotes bare
// placeholders so the document parses as JSON, then prunes keys/elements
// whose value is still a placeholder. If the template is not valid JSON it
// falls back to replacing placeholders with null.
func cleanUnresolved(s string) string {
	quoted := quoteBarePlaceholders(s)
	var root any
	if err := json.Unmarshal([]byte(quoted), &root); err == nil {
		root = pruneUnresolved(root)
		if encoded, err := json.Marshal(root); err == nil {
			return string(encoded)
		}
	}
	s = quotedPhRe.ReplaceAllString(s, "null")
	return placeholderRe.ReplaceAllString(s, "null")
}

func quoteBarePlaceholders(s string) string {
	locations := placeholderRe.FindAllStringIndex(s, -1)
	if len(locations) == 0 {
		return s
	}
	var b strings.Builder
	last := 0
	for _, loc := range locations {
		start, end := loc[0], loc[1]
		b.WriteString(s[last:start])
		alreadyQuoted := start > 0 && s[start-1] == '"' && end < len(s) && s[end] == '"'
		if alreadyQuoted {
			b.WriteString(s[start:end])
		} else {
			b.WriteByte('"')
			b.WriteString(s[start:end])
			b.WriteByte('"')
		}
		last = end
	}
	b.WriteString(s[last:])
	return b.String()
}

func pruneUnresolved(node any) any {
	switch n := node.(type) {
	case map[string]any:
		for key, value := range n {
			if s, ok := value.(string); ok && unresolvedRe.MatchString(s) {
				delete(n, key)
			} else {
				n[key] = pruneUnresolved(value)
			}
		}
		return n
	case []any:
		out := make([]any, 0, len(n))
		for _, value := range n {
			if s, ok := value.(string); ok && unresolvedRe.MatchString(s) {
				continue
			}
			out = append(out, pruneUnresolved(value))
		}
		return out
	}
	return node
}
