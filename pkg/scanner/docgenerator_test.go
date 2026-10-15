package scanner

import (
	"bytes"
	"image"
	"image/png"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func TestImg2PDFArgs(t *testing.T) {
	files := []string{"/tmp/a/page_001.png", "/tmp/a/page_002.png"}
	meta := PDFMetadata{Title: "2025-01-10_quittance_acme", Subject: "Controle annuel", Keywords: []string{"quittance", "acme"}}

	args := img2pdfArgs(files, "out.pdf", meta)

	if !slices.Equal(args[:2], files) {
		t.Fatalf("page files must come first (--keywords takes several values): %v", args)
	}
	has := func(flag, value string) bool {
		i := slices.Index(args, flag)
		return i >= 0 && i+1 < len(args) && args[i+1] == value
	}
	if !has("--title", meta.Title) || !has("--subject", meta.Subject) || !has("-o", "out.pdf") {
		t.Errorf("missing metadata or output: %v", args)
	}
	if !has("--keywords", "quittance,acme") {
		t.Errorf("keywords must be one comma-separated value: %v", args)
	}
}

func TestImg2PDFArgsOmitsEmptyMetadata(t *testing.T) {
	args := img2pdfArgs([]string{"p.png"}, "out.pdf", PDFMetadata{})
	for _, flag := range []string{"--title", "--subject", "--keywords"} {
		if slices.Contains(args, flag) {
			t.Errorf("%s should be omitted when empty: %v", flag, args)
		}
	}
}

func scannedDir(t *testing.T) string {
	t.Helper()
	dir := filepath.Join(t.TempDir(), "scan_20260101_101010")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	png.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 20, 20)))
	if err := os.WriteFile(filepath.Join(dir, "page_001.png"), buf.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
	return dir
}

func TestGeneratePDFNamesAndTags(t *testing.T) {
	if _, err := exec.LookPath("img2pdf"); err != nil {
		t.Skip("img2pdf not installed")
	}
	dir := scannedDir(t)
	dest := t.TempDir()
	os.WriteFile(filepath.Join(dest, "2025-01-10_quittance_acme.pdf"), []byte("existing"), 0o644)

	res := GeneratePDF(dir, dest, "2025-01-10_quittance_acme.pdf",
		PDFMetadata{Title: "Quittance ACME", Keywords: []string{"quittance", "acme"}})
	if !res.Success {
		t.Fatalf("generation failed: %v", res.Error)
	}
	if want := filepath.Join(dest, "2025-01-10_quittance_acme-2.pdf"); res.OutputPDF != want {
		t.Errorf("output = %q, want %q (existing file must not be overwritten)", res.OutputPDF, want)
	}
	data, err := os.ReadFile(res.OutputPDF)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "Quittance ACME") {
		t.Error("title metadata not found in PDF")
	}
	if _, err := os.Stat(dir); !os.IsNotExist(err) {
		t.Error("image directory should be removed after a successful build")
	}
}

func TestGeneratePDFDefaultName(t *testing.T) {
	if _, err := exec.LookPath("img2pdf"); err != nil {
		t.Skip("img2pdf not installed")
	}
	dir := scannedDir(t)
	dest := t.TempDir()

	res := GeneratePDF(dir, dest, "", PDFMetadata{})
	if !res.Success {
		t.Fatalf("generation failed: %v", res.Error)
	}
	if want := filepath.Join(dest, "scan_20260101_101010.pdf"); res.OutputPDF != want {
		t.Errorf("output = %q, want %q", res.OutputPDF, want)
	}
}
