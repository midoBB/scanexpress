package namer

import (
	"strings"
	"unicode/utf8"
)

// MaxGlossaryBytes caps the glossary sent to the model
const MaxGlossaryBytes = 8 * 1024

// BuildPrompt builds the instruction sent along with the first page
func BuildPrompt(glossary string) string {
	var b strings.Builder
	b.WriteString("Tu analyses la première page d'un document scanné afin de le nommer.\n")
	b.WriteString("Réponds uniquement avec le JSON demandé. Tout est en français, en minuscules, sans phrases.\n")
	b.WriteString("- date: la date d'émission du document au format YYYY-MM-DD, toujours la date écrite sur le document (jour avant mois). Même si elle est douteuse, donne ta meilleure lecture ; chaîne vide seulement si aucune date n'est visible\n")
	b.WriteString("- date_certain: true seulement si la date est clairement lisible ; false si elle est manuscrite et douteuse\n")
	b.WriteString("- type: exactement un mot de la liste des types du glossaire (autre si aucun ne convient)\n")
	b.WriteString("- subject: ce que le document est ou concerne, 1 à 3 mots, sans montant ni numéro\n")
	b.WriteString("- issuer: l'émetteur, avec l'alias du glossaire s'il existe, sinon le mot principal de son nom\n")
	b.WriteString("- person: la personne concernée au format canonique du glossaire (chaîne vide si aucune)\n")
	b.WriteString("- summary: une phrase décrivant le document, pour les métadonnées\n")

	if g := strings.TrimSpace(truncate(glossary, MaxGlossaryBytes)); g != "" {
		b.WriteString("\nGlossaire de l'utilisateur. Préfère ces termes et libellés quand ils correspondent au document :\n\n")
		b.WriteString(g)
		b.WriteString("\n")
	}
	return b.String()
}

// truncate cuts s to at most n bytes without splitting a UTF-8 sequence
func truncate(s string, n int) string {
	if len(s) <= n {
		return s
	}
	for n > 0 && !utf8.RuneStart(s[n]) {
		n--
	}
	return s[:n]
}
