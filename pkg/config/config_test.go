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

	cm.viper.Set("llm.model", "gemini-2.5-flash-lite")
	if got := cm.GetConfig().LLMModel; got != "gemini-2.5-flash-lite" {
		t.Errorf("got %q", got)
	}
}
