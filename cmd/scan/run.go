package scan

import (
	"fmt"
	"log/slog"
	"os"
	"os/exec"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/spf13/cobra"

	"scanexpress/pkg/applog"
	"scanexpress/pkg/config"
	"scanexpress/pkg/ui"
)

// checkDependencies verifies that all required external programs are available on PATH
func checkDependencies() error {
	requiredPrograms := []string{"scanimage", "img2pdf"}
	missingPrograms := []string{}

	for _, program := range requiredPrograms {
		_, err := exec.LookPath(program)
		if err != nil {
			missingPrograms = append(missingPrograms, program)
		}
	}

	if len(missingPrograms) > 0 {
		return fmt.Errorf("required programs not found: %v\nPlease install these programs and ensure they are in your PATH", missingPrograms)
	}

	return nil
}

func Run() {
	// Setup configuration manager
	cm, err := config.NewConfigManager()
	if err != nil {
		fmt.Printf("Error initializing config: %v\n", err)
		os.Exit(1)
	}

	// Define Cobra command
	rootCmd := &cobra.Command{
		Use:   "scan",
		Short: "List and select scanners using scanimage",
	}

	// Add flags
	var forceSelection bool
	rootCmd.Flags().BoolVarP(&forceSelection, "select", "s", false, "Force scanner selection even if one is already configured")
	var noAI bool
	rootCmd.Flags().BoolVarP(&noAI, "no-ai", "n", false, "Skip AI file naming and keep the scan_<timestamp>.pdf name")

	// Run command
	rootCmd.RunE = func(cmd *cobra.Command, args []string) error {
		// Diagnostics go to a file: the TUI owns the terminal
		logger, closeLog := applog.Open(applog.Path())
		defer closeLog()
		slog.SetDefault(logger)
		key, keySource := cm.ResolveAPIKeySource()
		slog.Info("scanexpress started", "log", applog.Path(), "no_ai", noAI,
			"key_set", key != "", "key_source", keySource, "model", cm.GetConfig().LLMModel,
			"glossary", config.GlossaryPath())

		// Check for required dependencies first
		if err := checkDependencies(); err != nil {
			fmt.Println(err)
			return err
		}

		// Create and initialize the UI model
		model := ui.NewModel(cm)
		model.NoAI = noAI

		// If we have a saved config and not forcing selection, set initial state to page count
		if !forceSelection && cm.HasValidSavedConfig() {
			config := cm.GetConfig()

			// Pre-fill model with saved config
			model.SelectedDevice = config.ScannerDevice
			model.SelectedTitle = config.ScannerTitle
			model.SaveFolder = config.SaveFolder
			model.ImagesFolder = config.ImagesFolder

			// Skip directly to page count state
			model.State = ui.StateEnteringPageCount

			fmt.Printf("Using saved scanner: %s\nSave folder: %s\nImages folder: %s\n",
				config.ScannerTitle, config.SaveFolder, config.ImagesFolder)
		}

		// Start the UI program
		p := tea.NewProgram(model)
		if _, err := p.Run(); err != nil {
			fmt.Printf("Error: %v\n", err)
			return err
		}

		return nil
	}

	if err := rootCmd.Execute(); err != nil {
		os.Exit(1)
	}
}
