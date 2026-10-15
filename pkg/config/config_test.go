package config

import (
	"testing"

	"github.com/spf13/viper"
)

func TestResolveAPIKeyPrefersEnvironment(t *testing.T) {
	v := viper.New()
	v.Set("llm.api_key", "from-config")
	cm := &ConfigManager{viper: v}

	t.Setenv("GEMINI_API_KEY", "")
	if got := cm.ResolveAPIKey(); got != "from-config" {
		t.Errorf("got %q, want config key", got)
	}

	t.Setenv("GEMINI_API_KEY", "from-env")
	if got := cm.ResolveAPIKey(); got != "from-env" {
		t.Errorf("got %q, want env key", got)
	}
}

func TestAPIKeySource(t *testing.T) {
	v := viper.New()
	cm := &ConfigManager{viper: v}

	t.Setenv("GEMINI_API_KEY", "")
	if _, src := cm.ResolveAPIKeySource(); src != "none" {
		t.Errorf("source = %q, want none", src)
	}

	v.Set("llm.api_key", "k")
	if _, src := cm.ResolveAPIKeySource(); src != "config" {
		t.Errorf("source = %q, want config", src)
	}

	t.Setenv("GEMINI_API_KEY", "e")
	if _, src := cm.ResolveAPIKeySource(); src != "env" {
		t.Errorf("source = %q, want env", src)
	}
}

func TestNoKeyMeansNamingDisabled(t *testing.T) {
	t.Setenv("GEMINI_API_KEY", "")
	cm := &ConfigManager{viper: viper.New()}
	if got := cm.ResolveAPIKey(); got != "" {
		t.Errorf("got %q, want empty", got)
	}
}

func TestLLMModelDefault(t *testing.T) {
	cm := &ConfigManager{viper: viper.New()}
	if got := cm.GetConfig().LLMModel; got != DefaultLLMModel {
		t.Errorf("got %q, want %q", got, DefaultLLMModel)
	}

	if DefaultLLMModel != "gemini-flash-lite-latest" {
		t.Errorf("default = %q", DefaultLLMModel)
	}

	cm.viper.Set("llm.model", "gemini-2.5-flash-lite")
	if got := cm.GetConfig().LLMModel; got != "gemini-2.5-flash-lite" {
		t.Errorf("got %q", got)
	}
}
