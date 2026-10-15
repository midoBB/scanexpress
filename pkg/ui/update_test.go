package ui

import (
	"errors"
	"strings"
	"testing"

	"scanexpress/pkg/applog"
)

// With NoAI set, the model must go straight to PDF generation even though an
// API key is available, and must not touch the config (nil here) at all.
func TestNoAISkipsNaming(t *testing.T) {
	t.Setenv("GEMINI_API_KEY", "some-key")
	m := Model{
		NoAI:          true,
		ScannedFiles:  []string{"/tmp/scan/page_001.png"},
		ScanOutputDir: "/tmp/scan",
		SaveFolder:    "/tmp/out",
	}

	got, cmd := m.afterLastPage()

	if state := got.(Model).State; state != StateGeneratingPDF {
		t.Errorf("state = %d, want StateGeneratingPDF (%d)", state, StateGeneratingPDF)
	}
	if cmd == nil {
		t.Error("expected a command that builds the PDF")
	}
}

func TestNamingFailureIsKeptForTheCompletionScreen(t *testing.T) {
	m := Model{State: StateSuggestingName, ScanOutputDir: "/tmp/scan", SaveFolder: "/tmp/out"}

	got, cmd := m.Update(NameSuggestedMsg{Err: errors.New("gemini returned 429 Too Many Requests")})
	next := got.(Model)

	if next.State != StateGeneratingPDF || cmd == nil {
		t.Errorf("failure must fall back to building the PDF, got state %d", next.State)
	}
	if !strings.Contains(next.NamingError, "429") {
		t.Errorf("NamingError = %q", next.NamingError)
	}

	next.State = StateScanComplete
	next.GeneratedPDF = "/tmp/out/scan_1.pdf"
	view := next.View()
	if !strings.Contains(view, "429") || !strings.Contains(view, applog.Path()) {
		t.Errorf("completion screen should explain the failure and point to the log:\n%s", view)
	}
}

func TestEmptySuggestionIsExplained(t *testing.T) {
	m := Model{State: StateSuggestingName, ScanOutputDir: "/tmp/scan", SaveFolder: "/tmp/out"}

	got, _ := m.Update(NameSuggestedMsg{})
	if note := got.(Model).NamingError; note == "" {
		t.Error("an empty suggestion must leave a reason behind")
	}
}
