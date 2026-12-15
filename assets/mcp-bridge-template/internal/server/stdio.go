package server

import (
	"bufio"
	"io"
	"log"
	"strings"

	"invok-mcp-bridge/internal/mcp"
)

// ServeStdio runs the stdio transport: one JSON-RPC message per line on
// stdin, responses written to stdout. All logging must go to stderr to keep
// the protocol stream clean.
func ServeStdio(stdin io.Reader, stdout io.Writer, handler *mcp.Handler, logger *log.Logger) error {
	logger.Println("stdio transport ready")

	scanner := bufio.NewScanner(stdin)
	scanner.Buffer(make([]byte, 0, 64*1024), maxRequestBytes)
	writer := bufio.NewWriter(stdout)

	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" {
			continue
		}
		response := handler.Handle([]byte(line))
		if response == nil {
			continue
		}
		if _, err := writer.Write(response); err != nil {
			return err
		}
		if err := writer.WriteByte('\n'); err != nil {
			return err
		}
		if err := writer.Flush(); err != nil {
			return err
		}
	}
	return scanner.Err()
}
