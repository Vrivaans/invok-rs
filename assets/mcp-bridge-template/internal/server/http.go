// Package server provides the Streamable HTTP (primary) and stdio
// (secondary) transports for the MCP bridge.
package server

import (
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"

	"invok-mcp-bridge/internal/mcp"
)

const maxRequestBytes = 10 << 20 // 10 MiB

// ServeHTTP starts the Streamable HTTP transport on addr. Clients connect to
// POST /mcp (JSON response mode). If accessToken is non-empty, requests must
// carry it either as "Authorization: Bearer <token>" or "X-MCP-Token".
func ServeHTTP(addr string, handler *mcp.Handler, accessToken string, logger *log.Logger) error {
	mux := http.NewServeMux()

	mux.HandleFunc("/healthz", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		fmt.Fprintln(w, "ok")
	})

	mux.HandleFunc("/mcp", func(w http.ResponseWriter, r *http.Request) {
		if accessToken != "" && !isAuthorized(r, accessToken) {
			http.Error(w, "Unauthorized", http.StatusUnauthorized)
			return
		}

		switch r.Method {
		case http.MethodPost:
			body, err := io.ReadAll(io.LimitReader(r.Body, maxRequestBytes))
			if err != nil || len(body) == 0 {
				http.Error(w, "Empty or unreadable request body", http.StatusBadRequest)
				return
			}
			response := handler.Handle(body)
			if response == nil {
				// Notification: acknowledged without a body.
				w.WriteHeader(http.StatusAccepted)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_, _ = w.Write(response)
		case http.MethodDelete:
			// Session termination: stateless server, nothing to clean up.
			w.WriteHeader(http.StatusOK)
		case http.MethodGet:
			// SSE streaming is not supported in v1; JSON response mode only.
			http.Error(w, "SSE not supported; use POST with JSON responses", http.StatusMethodNotAllowed)
		default:
			http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
		}
	})

	logger.Printf("Streamable HTTP transport listening on %s (endpoint: POST /mcp)", addr)
	return http.ListenAndServe(addr, mux)
}

func isAuthorized(r *http.Request, accessToken string) bool {
	authHeader := r.Header.Get("Authorization")
	if strings.HasPrefix(authHeader, "Bearer ") && strings.TrimPrefix(authHeader, "Bearer ") == accessToken {
		return true
	}
	return r.Header.Get("X-MCP-Token") == accessToken
}
