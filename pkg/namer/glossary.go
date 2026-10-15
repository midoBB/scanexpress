package namer

import (
	"errors"
	"os"
	"path/filepath"
)

const glossaryTemplate = `# Glossaire ScanExpress

Ce fichier est envoyé tel quel au modèle pour nommer vos documents scannés.
Décrivez ici vos personnes, vos types de documents et vos émetteurs.

## Personnes (nom canonique : écritures possibles)

## Types de documents (liste fermée)

facture, bon-livraison, quittance, recu, contrat, attestation, certificat,
acte, carte, ordonnance, courrier, autre

## Émetteurs (alias à utiliser)
`

// LoadGlossary reads the glossary at path, creating it from a template when it
// does not exist. The result is capped at MaxGlossaryBytes.
func LoadGlossary(path string) (string, error) {
	data, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			return "", err
		}
		if err := os.WriteFile(path, []byte(glossaryTemplate), 0o644); err != nil {
			return "", err
		}
		return "", nil
	}
	if err != nil {
		return "", err
	}
	return truncate(string(data), MaxGlossaryBytes), nil
}
