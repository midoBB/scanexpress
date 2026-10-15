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
	// Date says how far the date in Name can be trusted
	Date     DateStatus
	Summary  string
	Keywords []string
}

// DateStatus tells how reliable the date in a suggested name is. The scan date
// is never used: the name always carries the document's own date or a visible
// placeholder.
type DateStatus int

const (
	// DateRead: clearly legible on the document
	DateRead DateStatus = iota
	// DateUncertain: the model's best reading of a doubtful date
	DateUncertain
	// DateMissing: no usable date, the name carries MissingDate
	DateMissing
)

// MissingDate is the placeholder used when the document has no readable date.
// It sorts first and is easy to spot and fix.
const MissingDate = "0000-00-00"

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
// The date is the document's own, in whatever common format the model wrote
// it; when it cannot be parsed the name carries MissingDate. Name is empty
// when there is no subject, issuer or person.
func BuildSuggestion(m Meta) Suggestion {
	date, status := MissingDate, DateMissing
	if iso, ok := parseDate(m.Date); ok {
		date, status = iso, DateRead
		if !m.DateCertain {
			status = DateUncertain
		}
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
		Name:     stem + ".pdf",
		Date:     status,
		Summary:  strings.TrimSpace(m.Summary),
		Keywords: append([]string{typ}, parts...),
	}
}

// dateLayouts are the formats a model may plausibly return; day comes before
// month, as on Tunisian documents. Non-padded layouts also accept padded input.
var dateLayouts = []string{"2006-01-02", "2/1/2006", "2-1-2006", "2.1.2006", "2/1/06", "2-1-06", "2.1.06"}

// parseDate returns the date as YYYY-MM-DD, or false when it is not a real date
func parseDate(s string) (string, bool) {
	s = strings.TrimSpace(s)
	for _, layout := range dateLayouts {
		if t, err := time.Parse(layout, s); err == nil {
			return t.Format("2006-01-02"), true
		}
	}
	return "", false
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
