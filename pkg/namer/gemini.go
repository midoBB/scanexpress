package namer

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

const (
	// DefaultModel is the Gemini model used when none is configured
	DefaultModel = "gemini-3.5-flash"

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
	} `json:"candidates"`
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

	resp, err := httpClient.Do(req)
	if err != nil {
		return Meta{}, err
	}
	defer resp.Body.Close()

	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return Meta{}, err
	}
	if resp.StatusCode != http.StatusOK {
		return Meta{}, fmt.Errorf("gemini returned %s", resp.Status)
	}

	var out generateResponse
	if err := json.Unmarshal(body, &out); err != nil {
		return Meta{}, fmt.Errorf("decoding gemini response: %w", err)
	}
	if len(out.Candidates) == 0 || len(out.Candidates[0].Content.Parts) == 0 {
		return Meta{}, fmt.Errorf("gemini returned no candidates")
	}

	var meta Meta
	if err := json.Unmarshal([]byte(out.Candidates[0].Content.Parts[0].Text), &meta); err != nil {
		return Meta{}, fmt.Errorf("decoding document metadata: %w", err)
	}
	return meta, nil
}
