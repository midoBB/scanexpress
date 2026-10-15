package ui

import (
	"fmt"

	"scanexpress/pkg/applog"
	"scanexpress/pkg/namer"
)

// View renders the current UI state
func (m Model) View() string {
	switch m.State {
	case StateListingScanners:
		return fmt.Sprintf("%s Looking for scanners...", m.Spinner.View())

	case StateSelectingScanner:
		return m.List.View()

	case StateEnteringSaveFolder:
		return fmt.Sprintf(
			"Selected Scanner: %s\n\nSave scans to:\n\n%s\n\n(Press Enter to confirm, edit path to change)",
			m.SelectedTitle,
			m.FolderInput.View(),
		)

	case StateEnteringPageCount:
		return fmt.Sprintf(
			"Selected Scanner: %s\n\nHow many pages to scan?\n\n%s\n\n(Press Enter to confirm)",
			m.SelectedTitle,
			m.PageCountInput.View(),
		)

	case StateSelectingDuplexMode:
		duplex := "No"
		if m.IsDuplex {
			duplex = "Yes"
		}
		return fmt.Sprintf(
			"Selected Scanner: %s\n\nNumber of pages: %d\n\nIs this a double-sided (recto-verso) document? %s\n\n(Press y/n to select, Enter to confirm)",
			m.SelectedTitle,
			m.PageCount,
			duplex,
		)

	case StateWaitingForPageScan:
		return fmt.Sprintf(
			"Ready to scan page %d of %d\n\nPlace the document in the scanner and press Enter when ready.",
			m.CurrentPage,
			m.PageCount,
		)

	case StateScanningPage:
		return fmt.Sprintf(
			"%s Scanning page %d of %d...",
			m.Spinner.View(),
			m.CurrentPage,
			m.PageCount,
		)

	case StateGeneratingPDF:
		return fmt.Sprintf(
			"%s Creating PDF document from %d scanned pages...",
			m.Spinner.View(),
			len(m.ScannedFiles),
		)

	case StateSuggestingName:
		return fmt.Sprintf("%s Suggesting a file name... (Esc to skip)", m.Spinner.View())

	case StateConfirmingName:
		dateNote := "date read from the document"
		switch m.Suggestion.Date {
		case namer.DateUncertain:
			dateNote = "date uncertain: please check it against the document"
		case namer.DateMissing:
			dateNote = "no date found: replace " + namer.MissingDate + " with the document's date"
		}
		summary := ""
		if m.Suggestion.Summary != "" {
			summary = "\n" + m.Suggestion.Summary
		}
		return fmt.Sprintf(
			"Suggested file name (%s):%s\n\n%s.pdf\n\n(Enter to use it, Esc to keep the scan name)",
			dateNote,
			summary,
			m.NameInput.View(),
		)

	case StateScanComplete:
		if m.ScanError != nil {
			return fmt.Sprintf(
				"Scanning failed at page %d of %d\nError: %v\n\nScanned %d pages successfully.\nFiles are located at: %s\n\nPress Enter to exit.",
				m.CurrentPage,
				m.PageCount,
				m.ScanError,
				len(m.ScannedFiles),
				m.ScanOutputDir,
			)
		}

		pdfMessage := ""
		if m.GeneratedPDF != "" {
			pdfMessage = fmt.Sprintf("\n\nA PDF document was created at: %s", m.GeneratedPDF)
		}

		namingMessage := ""
		if m.NamingError != "" {
			namingMessage = fmt.Sprintf("\n\nAI naming did not work: %s\nDetails: %s", m.NamingError, applog.Path())
		}

		return fmt.Sprintf(
			"Scan completed successfully!\nScanned %d pages.%s%s\n\nPress Enter to exit.",
			m.PageCount,
			pdfMessage,
			namingMessage,
		)
	}

	return ""
}
