# Matrice clients, personas et distribution (GLOBAL-08, #1050)

Version de la matrice : 2 — 2026-12-31 — `rgaa-mcp` 0.2.0

Cette page dit, client par client, comment Holo Agency s'installe, par quel
transport il parle, comment l'accès est contrôlé et ce qui le prouve. Toute
évolution d'un client, d'un paquet ou d'un transport incrémente la version
ci-dessus. `scripts/tests/test_matrice_clients.py` vérifie la forme de cette
page en CI.

Le statut porte sur le parcours complet. `automatisé` indique un parcours
couvert en CI, `manuel` un parcours local à vérifier dans le client et
`non supporté` une cible hébergée dont la prise en charge reste à établir.
Les deux derniers statuts indiquent une validation de bout en bout en attente,
même quand des tests du serveur figurent dans la colonne Preuve.

## Matrice

| Client | OS | Persona | Plugin / paquet | Transport | Auth | Preuve | Statut |
|---|---|---|---|---|---|---|---|
| Claude Desktop Chat | Windows x86_64, macOS Intel, macOS Apple Silicon, Linux x86_64 | agence, auditeur | `holo-agency-<version>-<cible>.mcpb` ou configuration locale `claude_desktop_config.json` | stdio | licence locale (`license.toml` du dossier de configuration `rgaa`, ou `RGAA_LICENSE_KEY`) ; clé du fournisseur LLM saisie dans l'extension | `smoke-mcpb` (release) ; [procédure Claude Desktop](#claude-desktop-chat) | manuel |
| Claude Code | Linux, macOS, Windows | développeur, auditeur, agence | plugin `holo-agency` (marketplace `.claude-plugin`) et ses skills | stdio | licence locale (`RGAA_LICENSE_KEY`) | `smoke_stdio` (CI) ; `install-plugin-sources.test.sh` (CI) ; [procédure Claude Code](#claude-code) | manuel |
| Codex CLI | Linux, macOS, Windows | développeur, agence | plugin `holo-agency-codex` (marketplace locale) ou `[mcp_servers.rgaa-mcp]` dans `~/.codex/config.toml` | stdio | licence locale (`RGAA_LICENSE_KEY`) | `smoke_stdio` (CI) pour le serveur ; [procédure Codex](#codex-cli-et-codex-desktop) pour l'hôte | manuel |
| Codex Desktop / extension IDE | macOS, Windows | agence, auditeur | même `~/.codex/config.toml`, partagé avec la CLI | stdio | licence locale (`RGAA_LICENSE_KEY`) | [procédure Codex](#codex-cli-et-codex-desktop) | manuel |
| ChatGPT (web et desktop) | navigateur, macOS, Windows | agence, auditeur | connecteur MCP personnalisé | HTTP distant | OAuth 2.1 avec PKCE | contrat serveur OIDC testé, [procédure ChatGPT](#chatgpt) à exécuter | non supporté |
| Codex CLI distant | Linux, macOS, Windows | agence, auditeur | URL MCP dans `~/.codex/config.toml` | HTTP distant | OAuth 2.1 avec PKCE | contrat serveur OIDC testé, [procédure Codex](#codex-cli-distant) à exécuter | non supporté |
| Aucun client MCP (livrable) | tout OS | client final | rapport HTML / PDF et paquet de preuves livrés par l'agence | fichier | aucune (diffusion par l'agence) | tests de `rgaa-report` (CI) | automatisé |

`smoke_stdio` est `rgaa-rs/crates/rgaa-mcp/tests/smoke_stdio.rs` : le binaire
`rgaa-mcp` réel, démarré sans licence ni secret avec le profil `developer`, répond à `initialize`, liste
ses outils, exécute un audit statique (`a11y.lint_static`), rend un résultat,
puis refuse `a11y.analyze` avec l'erreur JSON-RPC de licence `-32002`.
`scripts/smoke-mcpb.py` rejoue le même parcours après installation de chaque
`.mcpb` publié, sur les quatre cibles de la release.

ChatGPT, d'après la documentation officielle d'OpenAI (consultée le
2026-12-28) : « ChatGPT connects to remote MCP servers » (pas de serveur stdio
local), protocoles « SSE and streaming HTTP », authentification « OAuth »,
« No authentication » ou les deux
([aide OpenAI](https://help.openai.com/en/articles/12584461-developer-mode-apps-and-full-mcp-connectors-in-chatgpt-beta),
[developer mode](https://developers.openai.com/api/docs/guides/developer-mode)).
Le [serveur hébergé](../connecteur-chatgpt-codex.md) fournit désormais le
contrat OAuth de #1056. Seuls ChatGPT et Codex CLI sont ciblés en v1 hébergée.
Les tests serveur ne valident ni les clients ni les offres commerciales.

Codex, d'après la [documentation MCP de Codex](https://developers.openai.com/codex/mcp)
(consultée le 2026-12-28) : un serveur stdio se déclare dans une table
`[mcp_servers.<nom>]` de `~/.codex/config.toml` (clé `command` obligatoire,
`args`, `env` facultatifs), ou par `codex mcp add <nom> -- <commande>` ; la
CLI, l'extension IDE et l'application desktop partagent ce fichier.

## Personas

En stdio et en HTTP, le profil par défaut est `minimal`. Pour retrouver le
catalogue précédent, définir `RGAA_MCP_PROFILE=developer` ou passer
`--profile developer` à `rgaa mcp-server` ou `rgaa-mcp-http`.

### Agence

Une agence audite les sites de ses comptes clients et leur livre rapports et
briefs. Elle installe Holo Agency sur le poste de ses consultants (Claude
Desktop via `.mcpb`, ou Claude Code / Codex via le plugin), avec une licence
d'agence et sa propre clé de fournisseur LLM. Profil d'outils conseillé :
`RGAA_MCP_PROFILE=account` pour le suivi des comptes, `RGAA_MCP_PROFILE=developer`
pour tout le reste.

### Auditeur

Un auditeur conduit l'audit RGAA d'un site et pose les décisions de revue
(c'est alors un relecteur, au sens du glossaire). Il travaille dans Claude
Desktop ou Claude Code, avec le profil `a11y`. Une licence couvrant l'audit
complet est nécessaire pour `a11y.analyze` ; l'audit statique reste ouvert au
palier gratuit.

### Développeur

Un développeur corrige le code d'un site à partir des constats. Il utilise
Claude Code ou Codex CLI sur son dépôt, avec `a11y.lint_static`, la
remédiation et la vérification de correctif, sans licence pour les outils
gratuits.

### Client final

Le client final de l'agence ne reçoit pas d'installation : il lit le rapport
et les preuves que l'agence lui livre. Aucun accès direct par ChatGPT n’est validé pour cette persona.

## Paquet signé, versionné, vérifié par hash

Chaque release publie `holo-agency-<version>-<cible>.mcpb`, sa somme
`<paquet>.mcpb.sha256` et une attestation de provenance GitHub (Sigstore,
signée par le workflow `Release`). La version du paquet est celle du crate
`rgaa-mcp` ; la release échoue si le tag diverge
(`scripts/check-holo-agency-contract.py`). Avant l'import :

```sh
sha256sum -c holo-agency-<version>-<cible>.mcpb.sha256
gh attestation verify holo-agency-<version>-<cible>.mcpb --repo hacienda-1/Holo-RGAA
```

La signature MCPB propre à Claude Desktop (`mcpb sign`, certificat de
signature de code) n'est pas posée : elle demande un certificat que le projet
ne détient pas. Claude Desktop affiche donc l'extension comme non signée.

## Procédures de validation manuelle

Pour les essais d’audit statique, démarrer le serveur avec
`RGAA_MCP_PROFILE=developer`. Avec le profil par défaut, vérifier que
`catalog.search` est visible et que `a11y.lint_static` est absent.

Chaque procédure se consigne avec la date, la version du client, l'OS, la
version du paquet et le résultat de chaque étape.

### Claude Desktop Chat

1. Télécharger le `.mcpb` de la cible et sa somme ; vérifier la somme et
   l'attestation (section précédente).
2. Ouvrir Claude Desktop → Réglages → Extensions → installer le fichier
   `.mcpb` ; choisir le profil MCP `developer`, renseigner les dossiers d'import et de sortie, laisser la clé
   du fournisseur vide (une clé en mode BYOK ouvre l'audit complet) et
   n'installer aucune licence.
3. Dans une conversation, vérifier que les outils Holo Agency sont listés.
4. Demander un audit statique d'un fichier HTML contenant `<img src="logo.png">` :
   un constat sur l'image doit revenir.
5. Demander un audit complet d'une URL : le refus de licence doit être
   affiché, sans plantage de l'extension.
6. Variante configuration locale : déclarer `rgaa-mcp` dans
   `claude_desktop_config.json` (`mcpServers.rgaa-mcp.command`), redémarrer,
   rejouer les étapes 3 à 5.

### Claude Code

1. Installer `rgaa-mcp` dans le `PATH` et le [plugin Holo Agency](../../rgaa-rs/plugins/holo-agency/README.md)
   avec `/plugin install holo-agency@holo-rgaa`, sans licence ni clé fournisseur.
2. Charger le [skill agency](../../rgaa-rs/plugins/holo-agency/skills/agency/SKILL.md)
   sur un compte fictif et vérifier que le plugin lance son serveur stdio.
3. Rejouer les étapes 3 à 5 de Claude Desktop dans cette session et consigner
   le résultat propre à Claude Code.

### Codex CLI et Codex Desktop

1. Installer par `./install.sh` (plugin `holo-agency-codex`) ou par
   `codex mcp add rgaa-mcp -- rgaa-mcp`.
2. `codex mcp list` doit afficher `rgaa-mcp`.
3. Dans une session Codex CLI, rejouer les étapes 3 à 5 de la procédure
   Claude Desktop.
4. Ouvrir Codex Desktop (même `~/.codex/config.toml`), approuver le serveur,
   rejouer les étapes 3 à 5.

### ChatGPT

Suivre la [procédure ChatGPT de #1056](../connecteur-chatgpt-codex.md#procédure-de-validation-chatgpt-humaine)
sur le web, puis vérifier le même connecteur dans l’application desktop,
y compris le refus pour une autre organisation.

### Codex CLI distant

Suivre la [procédure Codex CLI de #1056](../connecteur-chatgpt-codex.md#procédure-de-validation-codex-cli-humaine)
avec connexion OAuth et refus après déconnexion. Cet essai est indépendant
de la configuration locale et de Codex Desktop.
