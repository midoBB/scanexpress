package config

import (
	"os"
	"path"

	"github.com/adrg/xdg"
	"github.com/spf13/viper"

	"scanexpress/pkg/namer"
)

// DefaultImagesFolder is where the page images are kept until the PDF is
// generated: the program's cache folder, e.g. ~/.cache/scanexpress
func DefaultImagesFolder() string {
	return path.Join(xdg.CacheHome, "scanexpress")
}

// DefaultLLMModel is the Gemini model used for file naming when none is set
const DefaultLLMModel = namer.DefaultModel

// GlossaryPath is the Markdown glossary sent to the model for file naming
func GlossaryPath() string {
	return path.Join(xdg.ConfigHome, "scanexpress", "glossary.md")
}

// Config holds the application configuration
type Config struct {
	ScannerDevice string
	ScannerTitle  string
	SaveFolder    string
	// ImagesFolder is where the scanned page images are kept until the PDF is
	// generated. When empty, DefaultImagesFolder is used.
	ImagesFolder string
	// LLMAPIKey and LLMModel configure the optional Gemini file naming step.
	// The key may also come from the GEMINI_API_KEY environment variable.
	LLMAPIKey string
	LLMModel  string
}

// ConfigManager manages the application configuration
type ConfigManager struct {
	viper *viper.Viper
	path  string
}

// NewConfigManager creates a new ConfigManager
func NewConfigManager() (*ConfigManager, error) {
	v := viper.New()
	v.SetConfigName("config")
	v.SetConfigType("yaml")

	configPath := path.Join(xdg.ConfigHome, "scanexpress")
	v.AddConfigPath(configPath)

	// Create config directory if it doesn't exist
	if _, err := os.Stat(configPath); os.IsNotExist(err) {
		err = os.MkdirAll(configPath, 0755)
		if err != nil {
			return nil, err
		}
	}

	configFilePath := path.Join(configPath, "config.yaml")

	// Try to read config, ignore error if file doesn't exist
	_ = v.ReadInConfig()

	return &ConfigManager{
		viper: v,
		path:  configFilePath,
	}, nil
}

// GetConfig returns the current configuration
func (cm *ConfigManager) GetConfig() Config {
	imagesFolder := cm.viper.GetString("images.folder")
	if imagesFolder == "" {
		imagesFolder = DefaultImagesFolder()
	}

	llmModel := cm.viper.GetString("llm.model")
	if llmModel == "" {
		llmModel = DefaultLLMModel
	}

	return Config{
		LLMAPIKey:     cm.viper.GetString("llm.api_key"),
		LLMModel:      llmModel,
		ScannerDevice: cm.viper.GetString("scanner.device"),
		ScannerTitle:  cm.viper.GetString("scanner.title"),
		SaveFolder:    cm.viper.GetString("save.folder"),
		ImagesFolder:  imagesFolder,
	}
}

// ResolveAPIKey returns the Gemini API key: the GEMINI_API_KEY environment
// variable first, then llm.api_key from the config file. Empty means the file
// naming step is disabled.
func (cm *ConfigManager) ResolveAPIKey() string {
	key, _ := cm.ResolveAPIKeySource()
	return key
}

// ResolveAPIKeySource is ResolveAPIKey that also says where the key came from:
// "env", "config" or "none". Safe to log, unlike the key itself.
func (cm *ConfigManager) ResolveAPIKeySource() (key, source string) {
	if key := os.Getenv("GEMINI_API_KEY"); key != "" {
		return key, "env"
	}
	if key := cm.viper.GetString("llm.api_key"); key != "" {
		return key, "config"
	}
	return "", "none"
}

// SaveConfig saves the configuration
func (cm *ConfigManager) SaveConfig(config Config) error {
	cm.viper.Set("scanner.device", config.ScannerDevice)
	cm.viper.Set("scanner.title", config.ScannerTitle)
	cm.viper.Set("save.folder", config.SaveFolder)

	// Leave the images folder out of the file when it is the default, so the
	// config stays free of values the user did not pick
	if config.ImagesFolder != DefaultImagesFolder() {
		cm.viper.Set("images.folder", config.ImagesFolder)
	}

	return cm.viper.WriteConfigAs(cm.path)
}

// HasValidSavedConfig checks if we have valid saved configuration
func (cm *ConfigManager) HasValidSavedConfig() bool {
	config := cm.GetConfig()

	// Check if we have all necessary configuration
	if config.ScannerDevice == "" || config.ScannerTitle == "" || config.SaveFolder == "" {
		return false
	}

	// Check if the save folder exists
	if _, err := os.Stat(config.SaveFolder); os.IsNotExist(err) {
		return false
	}

	return true
}
