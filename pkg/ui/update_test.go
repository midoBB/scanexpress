package ui

import "testing"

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
