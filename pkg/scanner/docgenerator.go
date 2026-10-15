package scanner

import (
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"

	"scanexpress/pkg/namer"
)

// PDFGenerationResult holds the result of PDF generation
type PDFGenerationResult struct {
	Success   bool
	Error     error
	OutputPDF string // Path to the generated PDF
}

// PDFMetadata is embedded in the generated PDF; empty fields are left out
type PDFMetadata struct {
	Title    string
	Subject  string
	Keywords []string
}

// GeneratePDFMsg is sent when a PDF has been generated
type GeneratePDFMsg struct {
	Result PDFGenerationResult
}

// img2pdfArgs builds the img2pdf command line. The page files come first
// because --keywords accepts several values and would swallow them otherwise.
func img2pdfArgs(pngFiles []string, outPDF string, meta PDFMetadata) []string {
	args := append([]string{}, pngFiles...)
	if meta.Title != "" {
		args = append(args, "--title", meta.Title)
	}
	if meta.Subject != "" {
		args = append(args, "--subject", meta.Subject)
	}
	if len(meta.Keywords) > 0 {
		args = append(args, "--keywords", strings.Join(meta.Keywords, ","))
	}
	return append(args, "-o", outPDF)
}

// GeneratePDF converts scanned images to a PDF document
// It uses img2pdf to create the PDF from the images in the given directory,
// named pdfName (the image directory's name when empty) and carrying meta.
// The PDF is moved to destFolder without overwriting an existing file, and the
// image directory is removed
func GeneratePDF(imageDir, destFolder, pdfName string, meta PDFMetadata) PDFGenerationResult {
	// Build under the image directory's name; the final name is applied on move
	dirName := filepath.Base(imageDir)
	pdfFile := dirName + ".pdf"
	if pdfName == "" {
		pdfName = pdfFile
	}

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
	cmd := exec.Command("img2pdf", img2pdfArgs(pngFiles, pdfFile, meta)...)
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

	// Move the PDF to the destination folder, never over an existing file
	destPDFPath := namer.UniquePath(destFolder, pdfName)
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
