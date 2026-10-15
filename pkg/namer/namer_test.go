package namer

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestSlugify(t *testing.T) {
	cases := map[string]string{
		"Facture d'Électricité": "facture-d-electricite",
		"  Société Exemple  ":  "societe-exemple",
		"Cœur & Âme":            "coeur-ame",
		"العربية":               "",
		"A--B__C":               "a-b-c",
	}
	for in, want := range cases {
		if got := Slugify(in); got != want {
			t.Errorf("Slugify(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestBuildSuggestion(t *testing.T) {
	full := Meta{Date: "2025-01-10", DateCertain: true, Type: "Quittance", Subject: "Controle annuel",
		Issuer: "ACME", Person: "Jane Doe", Summary: "Controle annuel du 15/01/2025"}
	got := BuildSuggestion(full)
	if want := "2025-01-10_quittance_controle-annuel_acme_jane-doe.pdf"; got.Name != want {
		t.Errorf("name = %q, want %q", got.Name, want)
	}
	if got.Date != DateRead {
		t.Errorf("date status = %v, want DateRead", got.Date)
	}
	if got.Summary != full.Summary {
		t.Errorf("summary = %q", got.Summary)
	}
	wantKeywords := []string{"quittance", "controle-annuel", "acme", "jane-doe"}
	if strings.Join(got.Keywords, ",") != strings.Join(wantKeywords, ",") {
		t.Errorf("keywords = %v, want %v", got.Keywords, wantKeywords)
	}

	noPerson := full
	noPerson.Person = ""
	if got := BuildSuggestion(noPerson); got.Name != "2025-01-10_quittance_controle-annuel_acme.pdf" {
		t.Errorf("person should be omitted, got %q", got.Name)
	}
}

// The name always carries the document's own date; the scan date never
// stands in for it.
func TestBuildSuggestionUsesTheDocumentDate(t *testing.T) {
	base := Meta{Type: "facture", Subject: "carburant", Issuer: "initech"}

	cases := []struct {
		label      string
		date       string
		certain    bool
		wantName   string
		wantStatus DateStatus
	}{
		{"certain ISO", "2026-01-18", true, "2026-01-18_facture_carburant_initech.pdf", DateRead},
		{"uncertain keeps the model's reading", "2026-01-18", false, "2026-01-18_facture_carburant_initech.pdf", DateUncertain},
		{"DD/MM/YYYY", "18/01/2026", true, "2026-01-18_facture_carburant_initech.pdf", DateRead},
		{"D/M/YYYY", "9/3/2026", true, "2026-03-09_facture_carburant_initech.pdf", DateRead},
		{"DD-MM-YYYY", "18-01-2026", true, "2026-01-18_facture_carburant_initech.pdf", DateRead},
		{"two-digit year", "18/01/26", true, "2026-01-18_facture_carburant_initech.pdf", DateRead},
		{"missing", "", true, "0000-00-00_facture_carburant_initech.pdf", DateMissing},
		{"impossible", "2026-13-45", true, "0000-00-00_facture_carburant_initech.pdf", DateMissing},
		{"garbage", "hier", false, "0000-00-00_facture_carburant_initech.pdf", DateMissing},
	}
	for _, c := range cases {
		m := base
		m.Date, m.DateCertain = c.date, c.certain
		got := BuildSuggestion(m)
		if got.Name != c.wantName {
			t.Errorf("%s: name = %q, want %q", c.label, got.Name, c.wantName)
		}
		if got.Date != c.wantStatus {
			t.Errorf("%s: status = %v, want %v", c.label, got.Date, c.wantStatus)
		}
	}
}

func TestBuildSuggestionTypeAndEmpty(t *testing.T) {
	got := BuildSuggestion(Meta{Date: "2025-01-10", DateCertain: true, Issuer: "globex"})
	if want := "2025-01-10_autre_globex.pdf"; got.Name != want {
		t.Errorf("missing type should become autre: got %q, want %q", got.Name, want)
	}

	got = BuildSuggestion(Meta{Date: "2025-01-10", DateCertain: true, Type: "facture"})
	if got.Name != "" {
		t.Errorf("only a type is not enough to name a document, got %q", got.Name)
	}
}

func TestBuildSuggestionLengthCap(t *testing.T) {
	m := Meta{Date: "2025-01-10", DateCertain: true, Type: "facture",
		Subject: strings.Repeat("articles-divers-", 10), Issuer: strings.Repeat("a", 60), Person: "jane-doe"}
	got := BuildSuggestion(m)
	stem := strings.TrimSuffix(got.Name, ".pdf")
	if len(stem) > maxNameLength {
		t.Errorf("stem too long: %d", len(stem))
	}
	if strings.HasSuffix(stem, "-") || strings.HasSuffix(stem, "_") {
		t.Errorf("stem ends with a separator: %q", stem)
	}
	if !strings.HasPrefix(got.Name, "2025-01-10_facture_") {
		t.Errorf("date and type must survive truncation: %q", got.Name)
	}
}

func TestUniquePath(t *testing.T) {
	dir := t.TempDir()
	if got := UniquePath(dir, "a.pdf"); got != filepath.Join(dir, "a.pdf") {
		t.Errorf("unexpected %q", got)
	}
	os.WriteFile(filepath.Join(dir, "a.pdf"), nil, 0o644)
	os.WriteFile(filepath.Join(dir, "a-2.pdf"), nil, 0o644)
	if got := UniquePath(dir, "a.pdf"); got != filepath.Join(dir, "a-3.pdf") {
		t.Errorf("unexpected %q", got)
	}
}

func TestBuildPromptGlossary(t *testing.T) {
	p := BuildPrompt("Acme: employeur")
	if !strings.Contains(p, "Acme: employeur") {
		t.Error("glossary missing from prompt")
	}
	if !strings.Contains(p, "meilleure lecture") {
		t.Error("prompt must ask for a best-effort date even when it is doubtful")
	}
	for _, field := range []string{"date", "date_certain", "type", "subject", "issuer", "person", "summary"} {
		if !strings.Contains(p, field) {
			t.Errorf("prompt does not describe field %q", field)
		}
	}
	if p := BuildPrompt("   "); strings.Contains(p, "Glossaire") {
		t.Error("blank glossary should be omitted")
	}
	huge := strings.Repeat("é", MaxGlossaryBytes) // 2 bytes per rune
	p = BuildPrompt(huge)
	if len(p) > MaxGlossaryBytes+2048 {
		t.Errorf("prompt not truncated: %d bytes", len(p))
	}
}

func TestLoadGlossaryCreatesTemplate(t *testing.T) {
	path := filepath.Join(t.TempDir(), "sub", "glossary.md")
	if _, err := LoadGlossary(path); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path); err != nil {
		t.Errorf("template not created: %v", err)
	}
}

func TestPrepareImageDownscales(t *testing.T) {
	img := image.NewRGBA(image.Rect(0, 0, 4000, 2000))
	for x := 0; x < 4000; x += 50 {
		img.Set(x, 10, color.Black)
	}
	path := filepath.Join(t.TempDir(), "p.png")
	var buf bytes.Buffer
	png.Encode(&buf, img)
	os.WriteFile(path, buf.Bytes(), 0o644)

	data, err := PrepareImage(path)
	if err != nil {
		t.Fatal(err)
	}
	cfg, _, err := image.DecodeConfig(bytes.NewReader(data))
	if err != nil {
		t.Fatal(err)
	}
	// Handwritten dates need detail: the long edge is capped at 2048px
	if cfg.Width != 2048 || cfg.Height != 1024 {
		t.Errorf("got %dx%d, want 2048x1024", cfg.Width, cfg.Height)
	}
}

func geminiServer(t *testing.T, status int, text string) *httptest.Server {
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("x-goog-api-key") != "k" {
			t.Errorf("missing api key header")
		}
		if !strings.HasSuffix(r.URL.Path, ":generateContent") {
			t.Errorf("unexpected path %s", r.URL.Path)
		}
		var body map[string]any
		json.NewDecoder(r.Body).Decode(&body)
		if _, ok := body["generationConfig"].(map[string]any)["responseSchema"]; !ok {
			t.Errorf("responseSchema missing")
		}
		w.WriteHeader(status)
		resp := map[string]any{"candidates": []any{map[string]any{
			"content": map[string]any{"parts": []any{map[string]any{"text": text}}},
		}}}
		json.NewEncoder(w).Encode(resp)
	}))
}

func TestClientSuggest(t *testing.T) {
	srv := geminiServer(t, 200, `{"date":"2025-03-14","date_certain":true,"type":"facture","subject":"electricite","issuer":"umbrella","person":"","summary":"Facture UMBRELLA"}`)
	defer srv.Close()

	c := &Client{APIKey: "k", BaseURL: srv.URL}
	m, err := c.Suggest(context.Background(), []byte("jpeg"), "gloss")
	if err != nil {
		t.Fatal(err)
	}
	if m.Issuer != "umbrella" || m.Type != "facture" || !m.DateCertain || m.Summary != "Facture UMBRELLA" {
		t.Errorf("unexpected meta %+v", m)
	}
}

func TestClientSuggestErrors(t *testing.T) {
	bad := geminiServer(t, 200, `not json`)
	defer bad.Close()
	if _, err := (&Client{APIKey: "k", BaseURL: bad.URL}).Suggest(context.Background(), nil, ""); err == nil {
		t.Error("expected error on malformed metadata")
	}

	down := geminiServer(t, 500, `{}`)
	defer down.Close()
	if _, err := (&Client{APIKey: "k", BaseURL: down.URL}).Suggest(context.Background(), nil, ""); err == nil {
		t.Error("expected error on 500")
	}

	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		time.Sleep(200 * time.Millisecond)
	}))
	defer slow.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	if _, err := (&Client{APIKey: "k", BaseURL: slow.URL}).Suggest(ctx, nil, ""); err == nil {
		t.Error("expected timeout error")
	}
}

func TestSuggestDisabledWithoutKey(t *testing.T) {
	got, err := Suggest(context.Background(), Options{}, "whatever.png")
	if got.Name != "" || err != nil {
		t.Errorf("got %+v, %v", got, err)
	}
}

func TestSuggestEndToEnd(t *testing.T) {
	srv := geminiServer(t, 200, `{"date":"","date_certain":false,"type":"bon-livraison","subject":"fournitures-bureau","issuer":"globex","person":"","summary":"Bon de livraison GLOBEX"}`)
	defer srv.Close()

	img := image.NewRGBA(image.Rect(0, 0, 10, 10))
	path := filepath.Join(t.TempDir(), "page_001.png")
	var buf bytes.Buffer
	png.Encode(&buf, img)
	os.WriteFile(path, buf.Bytes(), 0o644)

	got, err := Suggest(context.Background(), Options{
		Client:       &Client{APIKey: "k", BaseURL: srv.URL},
		GlossaryPath: filepath.Join(t.TempDir(), "glossary.md"),
	}, path)
	if err != nil {
		t.Fatal(err)
	}
	if want := "0000-00-00_bon-livraison_fournitures-bureau_globex.pdf"; got.Name != want {
		t.Errorf("name = %q, want %q (no scan date in the name)", got.Name, want)
	}
	if got.Date != DateMissing {
		t.Errorf("date status = %v, want DateMissing", got.Date)
	}
}

func TestNormalizeFilename(t *testing.T) {
	cases := map[string]string{
		"2025-01-10_facture_umbrella":     "2025-01-10_facture_umbrella.pdf",
		"  2025-01-10_facture_umbrella  ": "2025-01-10_facture_umbrella.pdf",
		"2025-01-10_facture.PDF":      "2025-01-10_facture.pdf",
		"2025-01-10_facture.pdf":      "2025-01-10_facture.pdf",
		"Facture UMBRELLA/2025":           "facture-umbrella-2025.pdf", // no path separators allowed
		"../../etc/passwd":            "etc-passwd.pdf",
		"":                            "",
		"   ":                         "",
		".pdf":                        "",
	}
	for in, want := range cases {
		if got := NormalizeFilename(in); got != want {
			t.Errorf("NormalizeFilename(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestClientAcceptsModelResourceName(t *testing.T) {
	var path string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		path = r.URL.Path
		w.Write([]byte(`{"candidates":[{"content":{"parts":[{"text":"{}"}]}}]}`))
	}))
	defer srv.Close()

	for _, model := range []string{"gemini-3.5-flash", "models/gemini-3.5-flash"} {
		c := &Client{APIKey: "k", Model: model, BaseURL: srv.URL}
		if _, err := c.Suggest(context.Background(), nil, ""); err != nil {
			t.Fatal(err)
		}
		if want := "/models/gemini-3.5-flash:generateContent"; path != want {
			t.Errorf("model %q requested %q, want %q", model, path, want)
		}
	}
}

func TestDefaultModel(t *testing.T) {
	if DefaultModel != "gemini-flash-lite-latest" {
		t.Errorf("DefaultModel = %q", DefaultModel)
	}
}

// captureLogs routes the default logger into a buffer for the test
func captureLogs(t *testing.T) *bytes.Buffer {
	t.Helper()
	var buf bytes.Buffer
	old := slog.Default()
	slog.SetDefault(slog.New(slog.NewTextHandler(&buf, &slog.HandlerOptions{Level: slog.LevelDebug})))
	t.Cleanup(func() { slog.SetDefault(old) })
	return &buf
}

func TestFailureIsLoggedWithStatusAndBody(t *testing.T) {
	logs := captureLogs(t)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusTooManyRequests)
		w.Write([]byte(`{"error":{"message":"Quota exceeded for model"}}`))
	}))
	defer srv.Close()

	_, err := (&Client{APIKey: "super-secret-key", BaseURL: srv.URL}).Suggest(context.Background(), []byte("x"), "")
	if err == nil {
		t.Fatal("expected an error")
	}
	if !strings.Contains(err.Error(), "429") || !strings.Contains(err.Error(), "Quota exceeded") {
		t.Errorf("error should carry status and API message: %v", err)
	}
	out := logs.String()
	if !strings.Contains(out, "429") || !strings.Contains(out, "Quota exceeded") {
		t.Errorf("log should record status and body: %s", out)
	}
	if strings.Contains(out, "super-secret-key") {
		t.Error("API key leaked into the log")
	}
}

func TestSuccessIsLoggedWithoutSecrets(t *testing.T) {
	logs := captureLogs(t)
	srv := geminiServer(t, 200, `{"date":"2026-01-18","date_certain":false,"type":"facture","subject":"carburant","issuer":"initech","person":"","summary":"Facture"}`)
	defer srv.Close()

	_, err := (&Client{APIKey: "k", Model: "gemini-3.5-flash", BaseURL: srv.URL}).Suggest(context.Background(), []byte("x"), "")
	if err != nil {
		t.Fatal(err)
	}
	out := logs.String()
	for _, want := range []string{"gemini-3.5-flash", "date_certain=false", "2026-01-18", "elapsed"} {
		if !strings.Contains(out, want) {
			t.Errorf("log missing %q:\n%s", want, out)
		}
	}
}

func TestEmptyCandidatesLogsWhy(t *testing.T) {
	logs := captureLogs(t)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte(`{"promptFeedback":{"blockReason":"SAFETY"}}`))
	}))
	defer srv.Close()

	_, err := (&Client{APIKey: "k", BaseURL: srv.URL}).Suggest(context.Background(), []byte("x"), "")
	if err == nil || !strings.Contains(err.Error(), "SAFETY") {
		t.Errorf("error should explain the block: %v", err)
	}
	if !strings.Contains(logs.String(), "SAFETY") {
		t.Errorf("log should record the block reason: %s", logs.String())
	}
}
