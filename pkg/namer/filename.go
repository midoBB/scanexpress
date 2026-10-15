package namer

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"
	"unicode"

	"golang.org/x/text/runes"
	"golang.org/x/text/transform"
	"golang.org/x/text/unicode/norm"
)

// maxNameLength is the longest filename stem we generate, extension excluded
const maxNameLength = 80

// Meta is what the model extracts from the first page of a document
type Meta struct {
	Date        string `json:"date"`         // YYYY-MM-DD, empty when unknown
	DateCertain bool   `json:"date_certain"` // false when the date is illegible or guessed
	Type        string `json:"type"`         // one word from the glossary's closed list
	Subject     string `json:"subject"`      // 1 to 3 words
	Issuer      string `json:"issuer"`       // alias from the glossary, or the main word of the name
	Person      string `json:"person"`       // whom the document is about, empty when unnamed
	Summary     string `json:"summary"`      // one line, kept in PDF metadata only
}

// Suggestion is a proposed filename plus the metadata to embed in the PDF
type Suggestion struct {
	Name string // filename with .pdf extension; empty when nothing usable was found
	// DateFromDocument is false when the scan date had to stand in for the
	// document's own date, so the user can double-check it
	DateFromDocument bool
	Summary          string
	Keywords         []string
}

// Slugify turns free text into a lowercase ASCII, hyphen-separated slug
func Slugify(s string) string {
	t := transform.Chain(norm.NFD, runes.Remove(runes.In(unicode.Mn)), norm.NFC)
	stripped, _, err := transform.String(t, s)
	if err != nil {
		stripped = s
	}
	// Ligatures and letters that NFD does not decompose
	stripped = strings.NewReplacer("œ", "oe", "Œ", "oe", "æ", "ae", "Æ", "ae", "ß", "ss").Replace(stripped)

	var b strings.Builder
	lastHyphen := true // avoids a leading hyphen
	for _, r := range strings.ToLower(stripped) {
		switch {
		case r >= 'a' && r <= 'z', r >= '0' && r <= '9':
			b.WriteRune(r)
			lastHyphen = false
		default:
			if !lastHyphen {
				b.WriteRune('-')
				lastHyphen = true
			}
		}
	}
	return strings.Trim(b.String(), "-")
}

// BuildSuggestion assembles YYYY-MM-DD_<type>_<subject>_<issuer>[_<person>].pdf
// fallbackDate (YYYY-MM-DD) stands in when the date is missing, invalid or
// flagged uncertain. Name is empty when there is no subject, issuer or person.
func BuildSuggestion(m Meta, fallbackDate string) Suggestion {
	date, fromDoc := fallbackDate, false
	if m.DateCertain && validDate(m.Date) {
		date, fromDoc = m.Date, true
	}

	typ := Slugify(m.Type)
	if typ == "" {
		typ = "autre"
	}
	parts := []string{}
	for _, p := range []string{m.Subject, m.Issuer, m.Person} {
		if s := Slugify(p); s != "" {
			parts = append(parts, s)
		}
	}
	if len(parts) == 0 {
		return Suggestion{}
	}

	// Date and type always survive; the rest is added while it fits
	stem := date + "_" + typ
	for _, p := range parts {
		room := maxNameLength - len(stem) - 1
		if room <= 0 {
			break
		}
		if len(p) > room {
			p = strings.TrimRight(p[:room], "-")
		}
		if p == "" {
			break
		}
		stem += "_" + p
	}

	return Suggestion{
		Name:             stem + ".pdf",
		DateFromDocument: fromDoc,
		Summary:          strings.TrimSpace(m.Summary),
		Keywords:         append([]string{typ}, parts...),
	}
}

func validDate(s string) bool {
	_, err := time.Parse("2006-01-02", s)
	return err == nil
}

// UniquePath returns dir/name, or dir/<stem>-2.ext, -3, ... when it already exists
func UniquePath(dir, name string) string {
	candidate := filepath.Join(dir, name)
	if _, err := os.Stat(candidate); os.IsNotExist(err) {
		return candidate
	}
	ext := filepath.Ext(name)
	stem := strings.TrimSuffix(name, ext)
	for i := 2; ; i++ {
		candidate = filepath.Join(dir, fmt.Sprintf("%s-%d%s", stem, i, ext))
		if _, err := os.Stat(candidate); os.IsNotExist(err) {
			return candidate
		}
	}
}

// NormalizeFilename turns what the user typed into a safe PDF filename: the
// text is kept as typed, except that a value containing a path separator is
// slugified so the file cannot leave its folder. It returns "" for blank input.
func NormalizeFilename(input string) string {
	name := strings.TrimSpace(input)
	if strings.HasSuffix(strings.ToLower(name), ".pdf") {
		name = name[:len(name)-len(".pdf")]
	}
	if strings.ContainsAny(name, `/\`) {
		name = Slugify(name)
	}
	name = strings.TrimSpace(name)
	if name == "" {
		return ""
	}
	return name + ".pdf"
}
