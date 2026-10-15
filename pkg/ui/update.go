package ui

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"scanexpress/pkg/config"
	"scanexpress/pkg/namer"
	"scanexpress/pkg/scanner"
	"strconv"
	"strings"
	"time"

	"github.com/charmbracelet/bubbles/spinner"
	"github.com/charmbracelet/bubbles/textinput"
	tea "github.com/charmbracelet/bubbletea"
)

// ListScannersCmd returns a command that lists available scanners
func ListScannersCmd() tea.Cmd {
	return func() tea.Msg {
		result := scanner.ListScanners()
		return ScannersListedMsg{
			Scanners: result.Scanners,
			Error:    result.Error,
		}
	}
}

// ScanPageCmd returns a command that scans a single page
func ScanPageCmd(device, title string, outputFile string, isDuplex bool, pageNum int) tea.Cmd {
	return func() tea.Msg {
		result := scanner.ScanPage(device, outputFile, isDuplex, pageNum)
		resolvedDevice := ""

		// The device name embeds the USB bus/dev numbers, so it goes stale when
		// the scanner is moved to another port. Only when the saved device
		// fails to open do we re-detect it by title and retry.
		if !result.Success && result.Error != nil && strings.Contains(result.Error.Error(), "open of device") {
			resolved, err := scanner.ResolveDevice(device, title)
			if err != nil {
				result.Error = fmt.Errorf("%v (%v)", result.Error, err)
			} else if resolved.Device != device {
				resolvedDevice = resolved.Device
				result = scanner.ScanPage(resolved.Device, outputFile, isDuplex, pageNum)
			}
		}

		return PageScannedMsg{
			Result:         result,
			ResolvedDevice: resolvedDevice,
		}
	}
}

// GeneratePDFCmd returns a command that generates a PDF from scanned images
// An empty pdfName keeps the scan folder's timestamp name
func GeneratePDFCmd(imageDir, destFolder, pdfName string, meta scanner.PDFMetadata) tea.Cmd {
	return func() tea.Msg {
		result := scanner.GeneratePDF(imageDir, destFolder, pdfName, meta)
		return PDFGeneratedMsg{
			Result: result,
		}
	}
}

// SuggestNameCmd asks the LLM for a file name for the scanned document
func SuggestNameCmd(opt namer.Options, firstImage string) tea.Cmd {
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		suggestion, err := namer.Suggest(ctx, opt, firstImage)
		return NameSuggestedMsg{Suggestion: suggestion, Err: err}
	}
}

// generatePDF moves to PDF generation with the given name and metadata
func (m Model) generatePDF(pdfName string, meta scanner.PDFMetadata) (tea.Model, tea.Cmd) {
	m.State = StateGeneratingPDF
	return m, tea.Batch(
		m.Spinner.Tick,
		GeneratePDFCmd(m.ScanOutputDir, m.SaveFolder, pdfName, meta),
	)
}

// afterLastPage starts naming when an API key is configured, the scan has a
// first page to show the model and AI is not switched off; otherwise it builds
// the PDF straight away
func (m Model) afterLastPage() (tea.Model, tea.Cmd) {
	if m.NoAI {
		slog.Info("naming skipped", "reason", "--no-ai")
		return m.generatePDF("", scanner.PDFMetadata{})
	}

	key, source := m.ConfigManager.ResolveAPIKeySource()
	if key == "" || len(m.ScannedFiles) == 0 {
		slog.Info("naming skipped", "reason", "no API key or no scanned file",
			"key_source", source, "scanned_files", len(m.ScannedFiles))
		return m.generatePDF("", scanner.PDFMetadata{})
	}
	slog.Info("naming started", "key_source", source,
		"model", m.ConfigManager.GetConfig().LLMModel, "image", m.ScannedFiles[0])

	m.State = StateSuggestingName
	return m, tea.Batch(
		m.Spinner.Tick,
		SuggestNameCmd(namer.Options{
			APIKey:       key,
			Model:        m.ConfigManager.GetConfig().LLMModel,
			GlossaryPath: config.GlossaryPath(),
		}, m.ScannedFiles[0]),
	)
}

// pdfMetadata derives the PDF metadata from the confirmed file name and the
// model's suggestion
func pdfMetadata(pdfName string, s namer.Suggestion) scanner.PDFMetadata {
	return scanner.PDFMetadata{
		Title:    strings.TrimSuffix(pdfName, ".pdf"),
		Subject:  s.Summary,
		Keywords: s.Keywords,
	}
}

// Update handles state changes for the UI model
func (m Model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch m.State {
	case StateListingScanners:
		switch msg := msg.(type) {
		case ScannersListedMsg:
			if msg.Error != nil || len(msg.Scanners) == 0 {
				fmt.Printf("Error: No scanners found. Please connect a scanner and try again.\n")
				if msg.Error != nil {
					fmt.Printf("Details: %v\n", msg.Error)
				}
				return m, tea.Quit
			}

			// Store the scanner list
			m.Devices = make([]string, len(msg.Scanners))
			m.Titles = make([]string, len(msg.Scanners))
			for i, s := range msg.Scanners {
				m.Devices[i] = s.Device
				m.Titles[i] = s.Title
			}

			// Set the list items
			m.List.SetItems(ToListItems(msg.Scanners))
			m.State = StateSelectingScanner
			return m, nil

		case spinner.TickMsg:
			var cmd tea.Cmd
			m.Spinner, cmd = m.Spinner.Update(msg)
			return m, cmd
		}

	case StateSelectingScanner:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			if msg.Type == tea.KeyEnter {
				if m.List.SelectedItem() != nil {
					selected, ok := m.List.SelectedItem().(ScanItem)
					if ok {
						m.SelectedDevice = selected.Device
						m.SelectedTitle = selected.Title
						// Move to save folder input state
						m.State = StateEnteringSaveFolder
						return m, textinput.Blink
					}
				}
			}
		}

		var cmd tea.Cmd
		m.List, cmd = m.List.Update(msg)
		return m, cmd

	case StateEnteringSaveFolder:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			switch msg.Type {
			case tea.KeyEnter:
				m.SaveFolder = m.FolderInput.Value()

				// Validate folder path
				if _, err := os.Stat(m.SaveFolder); os.IsNotExist(err) {
					// Create the directory if it doesn't exist
					err := os.MkdirAll(m.SaveFolder, 0755)
					if err != nil {
						fmt.Printf("Error creating directory: %v\n", err)
						return m, tea.Quit
					}
				}

				// Save to config
				err := m.ConfigManager.SaveConfig(config.Config{
					ScannerDevice: m.SelectedDevice,
					ScannerTitle:  m.SelectedTitle,
					SaveFolder:    m.SaveFolder,
					ImagesFolder:  m.ImagesFolder,
				})
				if err != nil {
					fmt.Printf("Error saving config: %v\n", err)
				}

				// Move to page count input
				m.State = StateEnteringPageCount
				return m, textinput.Blink

			case tea.KeyCtrlC, tea.KeyEsc:
				return m, tea.Quit
			}

			var cmd tea.Cmd
			m.FolderInput, cmd = m.FolderInput.Update(msg)
			return m, cmd
		}

	case StateEnteringPageCount:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			switch msg.Type {
			case tea.KeyEnter:
				// Convert input to integer
				pageCount, err := strconv.Atoi(m.PageCountInput.Value())
				if err != nil || pageCount < 1 {
					// Default to 1 if invalid
					pageCount = 1
				}
				m.PageCount = pageCount

				// Move to duplex selection
				m.State = StateSelectingDuplexMode
				return m, nil

			case tea.KeyCtrlC, tea.KeyEsc:
				return m, tea.Quit

			case tea.KeyUp, tea.KeyLeft:
				// Increase page count
				currentValue := m.PageCountInput.Value()
				pageCount, err := strconv.Atoi(currentValue)
				if err != nil || pageCount < 1 {
					pageCount = 0
				}
				m.PageCountInput.SetValue(strconv.Itoa(pageCount + 1))
				return m, nil

			case tea.KeyDown, tea.KeyRight:
				// Decrease page count
				currentValue := m.PageCountInput.Value()
				pageCount, err := strconv.Atoi(currentValue)
				if err != nil || pageCount <= 1 {
					pageCount = 2
				}
				m.PageCountInput.SetValue(strconv.Itoa(pageCount - 1))
				return m, nil
			}

			// Handle additional keyboard shortcuts
			switch msg.String() {
			case "k", "p":
				// Increase page count
				currentValue := m.PageCountInput.Value()
				pageCount, err := strconv.Atoi(currentValue)
				if err != nil || pageCount < 1 {
					pageCount = 0
				}
				m.PageCountInput.SetValue(strconv.Itoa(pageCount + 1))
				return m, nil

			case "j", "n":
				// Decrease page count
				currentValue := m.PageCountInput.Value()
				pageCount, err := strconv.Atoi(currentValue)
				if err != nil || pageCount <= 1 {
					pageCount = 2
				}
				m.PageCountInput.SetValue(strconv.Itoa(pageCount - 1))
				return m, nil
			}

			var cmd tea.Cmd
			m.PageCountInput, cmd = m.PageCountInput.Update(msg)
			return m, cmd
		}

	case StateSelectingDuplexMode:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			switch msg.String() {
			case "y", "Y":
				m.IsDuplex = true
				return m, nil

			case "n", "N":
				m.IsDuplex = false
				return m, nil

			case "enter":
				// Create timestamp for scan directory
				timestamp := time.Now().Format("20060102_150405")
				m.ScanOutputDir = filepath.Join(m.ImagesBaseFolder(), "scan_"+timestamp)

				// Create scan directory
				err := os.MkdirAll(m.ScanOutputDir, 0755)
				if err != nil {
					fmt.Printf("Error creating directory: %v\n", err)
					return m, tea.Quit
				}

				// Initialize scanning state
				m.CurrentPage = 1
				m.ScannedFiles = []string{}

				// Move to waiting for first page
				m.State = StateWaitingForPageScan
				return m, nil

			case "ctrl+c", "esc":
				return m, tea.Quit
			}
		}

	case StateWaitingForPageScan:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			switch msg.Type {
			case tea.KeyEnter:
				// Move to scanning state
				m.State = StateScanningPage

				// Create output file path
				outputFile := filepath.Join(m.ScanOutputDir, fmt.Sprintf("page_%03d.png", m.CurrentPage))

				// Start scan
				return m, tea.Batch(
					m.Spinner.Tick,
					ScanPageCmd(m.SelectedDevice, m.SelectedTitle, outputFile, m.IsDuplex, m.CurrentPage),
				)

			case tea.KeyCtrlC, tea.KeyEsc:
				return m, tea.Quit
			}
		}

	case StateScanningPage:
		switch msg := msg.(type) {
		case spinner.TickMsg:
			var cmd tea.Cmd
			m.Spinner, cmd = m.Spinner.Update(msg)
			return m, cmd

		case PageScannedMsg:
			if msg.ResolvedDevice != "" {
				m.SelectedDevice = msg.ResolvedDevice
				cfg := m.ConfigManager.GetConfig()
				cfg.ScannerDevice = msg.ResolvedDevice
				if err := m.ConfigManager.SaveConfig(cfg); err != nil {
					fmt.Printf("Warning: could not update saved config: %v\n", err)
				}
			}
			if msg.Result.Success {
				// Add to scanned files
				m.ScannedFiles = append(m.ScannedFiles, msg.Result.FilePaths...)

				// Check if we've scanned all pages
				if m.CurrentPage >= m.PageCount {
					return m.afterLastPage()
				}

				// Move to next page
				m.CurrentPage++
				m.State = StateWaitingForPageScan
				return m, nil
			} else {
				// Scan failed
				m.ScanError = msg.Result.Error
				m.State = StateScanComplete
				return m, nil
			}

		case tea.KeyMsg:
			if msg.Type == tea.KeyCtrlC || msg.Type == tea.KeyEsc {
				return m, tea.Quit
			}
		}

	case StateGeneratingPDF:
		switch msg := msg.(type) {
		case spinner.TickMsg:
			var cmd tea.Cmd
			m.Spinner, cmd = m.Spinner.Update(msg)
			return m, cmd

		case PDFGeneratedMsg:
			if msg.Result.Success {
				m.GeneratedPDF = msg.Result.OutputPDF
			} else {
				m.ScanError = msg.Result.Error
			}
			// Move to completion state
			m.State = StateScanComplete
			return m, nil

		case tea.KeyMsg:
			if msg.Type == tea.KeyCtrlC || msg.Type == tea.KeyEsc {
				return m, tea.Quit
			}
		}

	case StateSuggestingName:
		switch msg := msg.(type) {
		case spinner.TickMsg:
			var cmd tea.Cmd
			m.Spinner, cmd = m.Spinner.Update(msg)
			return m, cmd

		case NameSuggestedMsg:
			// Any failure keeps the timestamp name, and the reason is kept
			// for the completion screen
			if msg.Err != nil {
				slog.Error("naming failed, keeping the scan name", "err", msg.Err)
				m.NamingError = msg.Err.Error()
				return m.generatePDF("", scanner.PDFMetadata{})
			}
			if msg.Suggestion.Name == "" {
				slog.Warn("model gave nothing usable to name the document")
				m.NamingError = "the model returned no subject, issuer or person to build a name from"
				return m.generatePDF("", scanner.PDFMetadata{})
			}
			m.Suggestion = msg.Suggestion
			m.NameInput.SetValue(strings.TrimSuffix(msg.Suggestion.Name, ".pdf"))
			m.NameInput.CursorEnd()
			m.NameInput.Focus()
			m.State = StateConfirmingName
			return m, textinput.Blink

		case tea.KeyMsg:
			switch msg.Type {
			case tea.KeyEsc:
				// Skip the suggestion and keep the timestamp name
				return m.generatePDF("", scanner.PDFMetadata{})
			case tea.KeyCtrlC:
				return m, tea.Quit
			}
		}

	case StateConfirmingName:
		switch msg := msg.(type) {
		case tea.KeyMsg:
			switch msg.Type {
			case tea.KeyEnter:
				name := namer.NormalizeFilename(m.NameInput.Value())
				return m.generatePDF(name, pdfMetadata(name, m.Suggestion))

			case tea.KeyEsc:
				// Keep the timestamp name but still embed the metadata
				return m.generatePDF("", pdfMetadata(filepath.Base(m.ScanOutputDir), m.Suggestion))

			case tea.KeyCtrlC:
				return m, tea.Quit
			}

			var cmd tea.Cmd
			m.NameInput, cmd = m.NameInput.Update(msg)
			return m, cmd
		}

	case StateScanComplete:
		return m, tea.Quit
	}

	return m, nil
}
