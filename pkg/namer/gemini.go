package namer

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"strings"
	"time"
)

const (
	// DefaultModel is the Gemini model used when none is configured
	DefaultModel = "gemini-flash-lite-latest"

	defaultBaseURL = "https://generativelanguage.googleapis.com/v1beta"
	requestTimeout = 20 * time.Second
)

// Client talks to the Gemini generateContent API
type Client struct {
	APIKey  string
	Model   string
	BaseURL string       // defaults to the public endpoint; overridden in tests
	HTTP    *http.Client // defaults to a client with a 20s timeout
}

type part struct {
	Text       string      `json:"text,omitempty"`
	InlineData *inlineData `json:"inline_data,omitempty"`
}

type inlineData struct {
	MimeType string `json:"mime_type"`
	Data     string `json:"data"`
}

type generateRequest struct {
	Contents []struct {
		Parts []part `json:"parts"`
	} `json:"contents"`
	GenerationConfig map[string]any `json:"generationConfig"`
}

type generateResponse struct {
	Candidates []struct {
		Content struct {
			Parts []struct {
				Text string `json:"text"`
			} `json:"parts"`
		} `json:"content"`
		FinishReason string `json:"finishReason"`
	} `json:"candidates"`
	PromptFeedback struct {
		BlockReason string `json:"blockReason"`
	} `json:"promptFeedback"`
}

// StatusError is a non-200 answer from the API
type StatusError struct {
	Code   int
	Status string
	Body   string
}

func (e *StatusError) Error() string {
	return fmt.Sprintf("gemini returned %s: %s", e.Status, e.Body)
}

// snippet shortens a response body for logs and error messages
func snippet(b []byte) string {
	const max = 500
	if len(b) > max {
		return string(b[:max]) + "..."
	}
	return string(b)
}

// responseSchema forces the model to answer with the Meta fields
var responseSchema = map[string]any{
	"type": "OBJECT",
	"properties": map[string]any{
		"date":         map[string]any{"type": "STRING"},
		"date_certain": map[string]any{"type": "BOOLEAN"},
		"type":         map[string]any{"type": "STRING"},
		"subject":      map[string]any{"type": "STRING"},
		"issuer":       map[string]any{"type": "STRING"},
		"person":       map[string]any{"type": "STRING"},
		"summary":      map[string]any{"type": "STRING"},
	},
	"required": []string{"date", "date_certain", "type", "subject", "issuer", "person", "summary"},
}

// Suggest asks the model to describe the document shown in the JPEG image
func (c *Client) Suggest(ctx context.Context, jpegData []byte, glossary string) (Meta, error) {
	model := c.Model
	if model == "" {
		model = DefaultModel
	}
	// The API lists models as "models/<id>"; accept either spelling
	model = strings.TrimPrefix(model, "models/")
	base := c.BaseURL
	if base == "" {
		base = defaultBaseURL
	}
	httpClient := c.HTTP
	if httpClient == nil {
		httpClient = &http.Client{Timeout: requestTimeout}
	}

	var reqBody generateRequest
	reqBody.Contents = []struct {
		Parts []part `json:"parts"`
	}{{Parts: []part{
		{Text: BuildPrompt(glossary)},
		{InlineData: &inlineData{MimeType: "image/jpeg", Data: base64.StdEncoding.EncodeToString(jpegData)}},
	}}}
	reqBody.GenerationConfig = map[string]any{
		"responseMimeType": "application/json",
		"responseSchema":   responseSchema,
		"temperature":      0.1,
	}

	payload, err := json.Marshal(reqBody)
	if err != nil {
		return Meta{}, err
	}

	url := fmt.Sprintf("%s/models/%s:generateContent", base, model)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(payload))
	if err != nil {
		return Meta{}, err
	}
	req.Header.Set("Content-Type", "application/json")
	// Header rather than ?key= so the key never lands in logs or error strings
	req.Header.Set("x-goog-api-key", c.APIKey)

	log := slog.Default()
	log.Debug("gemini request", "model", model, "image_bytes", len(jpegData), "prompt_bytes", len(BuildPrompt(glossary)))

	start := time.Now()
	resp, err := httpClient.Do(req)
	if err != nil {
		log.Error("gemini request failed", "model", model, "elapsed", time.Since(start), "err", err)
		return Meta{}, err
	}
	defer resp.Body.Close()

	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		log.Error("gemini response unreadable", "model", model, "elapsed", time.Since(start), "err", err)
		return Meta{}, err
	}
	if resp.StatusCode != http.StatusOK {
		log.Error("gemini error response", "model", model, "status", resp.Status, "elapsed", time.Since(start), "body", snippet(body))
		return Meta{}, &StatusError{Code: resp.StatusCode, Status: resp.Status, Body: snippet(body)}
	}

	var out generateResponse
	if err := json.Unmarshal(body, &out); err != nil {
		log.Error("gemini response not JSON", "model", model, "body", snippet(body), "err", err)
		return Meta{}, fmt.Errorf("decoding gemini response: %w", err)
	}
	if len(out.Candidates) == 0 || len(out.Candidates[0].Content.Parts) == 0 {
		reason := out.PromptFeedback.BlockReason
		if len(out.Candidates) > 0 {
			reason = out.Candidates[0].FinishReason
		}
		log.Error("gemini returned no content", "model", model, "reason", reason, "body", snippet(body))
		return Meta{}, fmt.Errorf("gemini returned no content (reason: %s)", reason)
	}

	text := out.Candidates[0].Content.Parts[0].Text
	var meta Meta
	if err := json.Unmarshal([]byte(text), &meta); err != nil {
		log.Error("gemini answer is not the expected JSON", "model", model,
			"finish_reason", out.Candidates[0].FinishReason, "text", snippet([]byte(text)), "err", err)
		return Meta{}, fmt.Errorf("decoding document metadata: %w", err)
	}

	log.Info("gemini answered", "model", model, "elapsed", time.Since(start),
		"finish_reason", out.Candidates[0].FinishReason,
		"date", meta.Date, "date_certain", meta.DateCertain, "type", meta.Type,
		"subject", meta.Subject, "issuer", meta.Issuer, "person", meta.Person)
	return meta, nil
}
