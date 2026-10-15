package config

import (
	"os"
	"path"

	"github.com/adrg/xdg"
	"github.com/spf13/viper"
)

// DefaultImagesFolder is where the page images are kept until the PDF is
// generated: the program's cache folder, e.g. ~/.cache/scanexpress
func DefaultImagesFolder() string {
	return path.Join(xdg.CacheHome, "scanexpress")
}

// Config holds the application configuration
type Config struct {
	ScannerDevice string
	ScannerTitle  string
	SaveFolder    string
	// ImagesFolder is where the scanned page images are kept until the PDF is
	// generated. When empty, DefaultImagesFolder is used.
	ImagesFolder string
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

	return Config{
		ScannerDevice: cm.viper.GetString("scanner.device"),
		ScannerTitle:  cm.viper.GetString("scanner.title"),
		SaveFolder:    cm.viper.GetString("save.folder"),
		ImagesFolder:  imagesFolder,
	}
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
