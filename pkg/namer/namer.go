package namer

import (
	"context"
	"time"
)

// Options configures a naming request
type Options struct {
	APIKey       string
	Model        string
	GlossaryPath string
	// Now supplies the fallback date; defaults to time.Now
	Now func() time.Time
	// Client overrides the API client (tests)
	Client *Client
}

// Suggest proposes a filename and PDF metadata for the document whose first
// page is at firstImage. It returns a zero Suggestion and no error when the
// feature is disabled (no API key).
func Suggest(ctx context.Context, opt Options, firstImage string) (Suggestion, error) {
	if opt.APIKey == "" && opt.Client == nil {
		return Suggestion{}, nil
	}

	jpegData, err := PrepareImage(firstImage)
	if err != nil {
		return Suggestion{}, err
	}

	glossary, err := LoadGlossary(opt.GlossaryPath)
	if err != nil {
		// A missing or unreadable glossary should not block naming
		glossary = ""
	}

	client := opt.Client
	if client == nil {
		client = &Client{APIKey: opt.APIKey, Model: opt.Model}
	}
	meta, err := client.Suggest(ctx, jpegData, glossary)
	if err != nil {
		return Suggestion{}, err
	}

	now := time.Now
	if opt.Now != nil {
		now = opt.Now
	}
	return BuildSuggestion(meta, now().Format("2006-01-02")), nil
}
