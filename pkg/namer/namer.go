package namer

import (
	"context"
	"log/slog"
)

// Options configures a naming request
type Options struct {
	APIKey       string
	Model        string
	GlossaryPath string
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

	log := slog.Default()

	jpegData, err := PrepareImage(firstImage)
	if err != nil {
		log.Error("preparing image failed", "image", firstImage, "err", err)
		return Suggestion{}, err
	}

	glossary, err := LoadGlossary(opt.GlossaryPath)
	if err != nil {
		// A missing or unreadable glossary should not block naming
		log.Warn("glossary unreadable, continuing without it", "path", opt.GlossaryPath, "err", err)
		glossary = ""
	} else {
		log.Debug("glossary loaded", "path", opt.GlossaryPath, "bytes", len(glossary))
	}

	client := opt.Client
	if client == nil {
		client = &Client{APIKey: opt.APIKey, Model: opt.Model}
	}
	meta, err := client.Suggest(ctx, jpegData, glossary)
	if err != nil {
		return Suggestion{}, err
	}

	suggestion := BuildSuggestion(meta)
	log.Info("suggestion built", "name", suggestion.Name, "date_status", suggestion.Date)
	return suggestion, nil
}
