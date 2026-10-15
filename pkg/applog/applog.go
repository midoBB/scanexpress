// Package applog sets up the diagnostic log. The TUI owns the terminal, so
// diagnostics go to a file instead of stdout.
package applog

import (
	"io"
	"log/slog"
	"os"
	"path"
	"path/filepath"

	"github.com/adrg/xdg"
)

// maxLogBytes is the size above which the log is started afresh on open
const maxLogBytes = 512 * 1024

// Path is where the log lives, e.g. ~/.local/state/scanexpress/scanexpress.log
func Path() string {
	return path.Join(xdg.StateHome, "scanexpress", "scanexpress.log")
}

// Open returns a logger writing to the file at logPath and a function that
// closes it. The folder is created if needed and an oversized file is
// truncated. When the file cannot be opened the logger discards its output, so
// logging never stops a scan.
func Open(logPath string) (*slog.Logger, func()) {
	discard := slog.New(slog.NewTextHandler(io.Discard, nil))

	if err := os.MkdirAll(filepath.Dir(logPath), 0o755); err != nil {
		return discard, func() {}
	}
	flags := os.O_CREATE | os.O_WRONLY | os.O_APPEND
	if info, err := os.Stat(logPath); err == nil && info.Size() > maxLogBytes {
		flags = os.O_CREATE | os.O_WRONLY | os.O_TRUNC
	}
	f, err := os.OpenFile(logPath, flags, 0o644)
	if err != nil {
		return discard, func() {}
	}

	logger := slog.New(slog.NewTextHandler(f, &slog.HandlerOptions{Level: slog.LevelDebug}))
	return logger, func() { f.Close() }
}
