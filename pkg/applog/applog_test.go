package applog

import (
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestOpenWritesToFileAndCreatesFolders(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state", "scanexpress", "scanexpress.log")

	logger, closeLog := Open(path)
	logger.Info("naming started", "model", "gemini-3.5-flash")
	closeLog()

	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "naming started") || !strings.Contains(string(data), "model=gemini-3.5-flash") {
		t.Errorf("log content = %q", data)
	}
}

func TestOpenAppendsAcrossRuns(t *testing.T) {
	path := filepath.Join(t.TempDir(), "a.log")
	for _, msg := range []string{"first run", "second run"} {
		logger, closeLog := Open(path)
		logger.Info(msg)
		closeLog()
	}
	data, _ := os.ReadFile(path)
	if !strings.Contains(string(data), "first run") || !strings.Contains(string(data), "second run") {
		t.Errorf("log content = %q", data)
	}
}

func TestOpenTruncatesOversizedLog(t *testing.T) {
	path := filepath.Join(t.TempDir(), "a.log")
	os.WriteFile(path, []byte(strings.Repeat("x", maxLogBytes+1)), 0o644)

	logger, closeLog := Open(path)
	logger.Info("fresh")
	closeLog()

	data, _ := os.ReadFile(path)
	if len(data) > 4096 || !strings.Contains(string(data), "fresh") {
		t.Errorf("log not truncated: %d bytes", len(data))
	}
}

func TestOpenFallsBackWhenFileIsUnwritable(t *testing.T) {
	// A directory where the file should be makes opening it fail
	path := t.TempDir()

	logger, closeLog := Open(path)
	defer closeLog()

	if logger == nil {
		t.Fatal("expected a usable logger even when the file cannot be opened")
	}
	logger.Info("must not panic")
	var _ *slog.Logger = logger
}
