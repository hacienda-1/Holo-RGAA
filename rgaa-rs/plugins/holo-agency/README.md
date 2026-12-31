# Holo Agency

Plugin Claude Code de l'espace de travail agence Holo. Il déclare directement
`rgaa-mcp` et ne dépend d'aucun plugin autonome. Installez `rgaa-mcp` via
[`install.sh`](../../../../install.sh), puis `/plugin install holo-agency@holo-rgaa`.

Les commandes et compétences gardent `compte_id` et l'actif dans le contexte,
utilisent les outils MCP disponibles et laissent les décisions commerciales et
les validations à une personne.

## Mise en route

Lancez `/onboarding`. À l'installation, renseignez l'URL et la clé de l'API
Compte ; le catalogue, les leviers et les règles sont facultatifs mais vont
ensemble. Codex n'a pas de configuration de plugin : exportez
`RGAA_COMPTE_BASE_URL`, `RGAA_COMPTE_API_KEY`, `RGAA_COMPTE_CATALOGUE`,
`RGAA_COMPTE_LEVIERS` et `RGAA_COMPTE_REGLES` avant de le lancer.
