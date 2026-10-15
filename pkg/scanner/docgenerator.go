package scanner

import (
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
)

// PDFGenerationResult holds the result of PDF generation
type PDFGenerationResult struct {
	Success   bool
	Error     error
	OutputPDF string // Path to the generated PDF
}

// GeneratePDFMsg is sent when a PDF has been generated
type GeneratePDFMsg struct {
	Result PDFGenerationResult
}

// GeneratePDF converts scanned images to a PDF document
// It uses img2pdf to create the PDF from the images in the given directory
// The PDF is moved to destFolder and the image directory is removed
func GeneratePDF(imageDir, destFolder string) PDFGenerationResult {
	// Get the image directory name for the PDF filename
	dirName := filepath.Base(imageDir)
	pdfFile := dirName + ".pdf"

	// Get list of all PNG files in the directory
	pngFiles, err := filepath.Glob(filepath.Join(imageDir, "page_*.png"))
	if err != nil {
		return PDFGenerationResult{
			Success:   false,
			Error:     fmt.Errorf("failed to list PNG files: %v", err),
			OutputPDF: "",
		}
	}

	// Sort files in proper order to maintain page sequence
	sort.Strings(pngFiles)

	// Check if we have any files
	if len(pngFiles) == 0 {
		return PDFGenerationResult{
			Success:   false,
			Error:     fmt.Errorf("no PNG files found in directory"),
			OutputPDF: "",
		}
	}

	// Prepare command with img2pdf and all files as individual arguments
	args := append(pngFiles, "-o", pdfFile)
	cmd := exec.Command("img2pdf", args...)
	cmd.Dir = imageDir // Set working directory to the image directory
	output, err := cmd.CombinedOutput()

	// Check if command succeeded
	if err != nil {
		return PDFGenerationResult{
			Success:   false,
			Error:     fmt.Errorf("PDF generation failed: %v - %s", err, string(output)),
			OutputPDF: "",
		}
	}

	// Move the PDF to the destination folder
	destPDFPath := filepath.Join(destFolder, pdfFile)
	err = moveFile(filepath.Join(imageDir, pdfFile), destPDFPath)
	if err != nil {
		return PDFGenerationResult{
			Success:   false,
			Error:     fmt.Errorf("failed to move PDF: %v", err),
			OutputPDF: destPDFPath,
		}
	}

	// Clean up the image directory (best effort, don't fail if this doesn't work)
	os.RemoveAll(imageDir)

	return PDFGenerationResult{
		Success:   true,
		OutputPDF: destPDFPath,
	}
}

// moveFile moves src to dst, falling back to a copy when src and dst are on
// different filesystems (the images folder is configurable, so it may well be)
func moveFile(src, dst string) error {
	err := os.Rename(src, dst)
	if err == nil {
		return nil
	}

	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()

	out, err := os.Create(dst)
	if err != nil {
		return err
	}
	defer out.Close()

	if _, err := io.Copy(out, in); err != nil {
		return err
	}
	if err := out.Close(); err != nil {
		return err
	}

	return os.Remove(src)
}
