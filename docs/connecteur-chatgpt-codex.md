# Connecteur MCP distant : ChatGPT et Codex CLI (#1056)

Ce document décrit le contrat du serveur MCP **hébergé** de Holo, distinct du
paquet Claude Desktop (`docs/mcpb.md`) et du mode local (`docs/plugin-integration.md`).

| | Mode local | Mode hébergé (ce document) |
|---|---|---|
| Clients | Claude Desktop, Claude Code, Codex CLI en local | ChatGPT (web et app desktop), Codex CLI distant |
| Écoute | loopback | instance par agence, OVHcloud UE (#574) |
| Authentification | jeton fixe `RGAA_MCP_TOKEN` / `RGAA_MCP_IDENTITES` | OAuth 2.1 + PKCE, jetons JWT d'un IdP OIDC externe |
| Binaire | `rgaa mcp-server` ou `rgaa-mcp-http` | le même binaire, variables `RGAA_MCP_OIDC_*` |

Contrat : `POST /mcp` (JSON-RPC, `protocolVersion` annoncé `2025-03-26`, inchangé),
`GET /mcp/events` (SSE), `GET /health`, et en mode hébergé
`GET /.well-known/oauth-protected-resource[/mcp]` (RFC 9728). Version : celle de
la crate `rgaa-mcp-http`, renvoyée par `/health` et `initialize`.

## Cibles

| Cible | Statut |
|---|---|
| ChatGPT — connecteur web (même connecteur dans l'app desktop) | cible v1 ; contrat couvert par `crates/rgaa-mcp-http/tests/oidc.rs`, validation réelle à faire avec la procédure ci-dessous |
| Codex CLI (serveur distant) | cible v1 ; même couverture, validation réelle à faire avec la procédure ci-dessous |
| Toute autre cible (Cursor, Le Chat, Gemini, …) | **non validée** |

Une cible ne passe à « validée » qu'après le passage complet de la procédure :
installation, `tools/list`, audit, résultat, refus d'authentification.

## Modèle d'autorisation

Holo n'héberge aucun serveur d'autorisation. Le fournisseur d'identité (Keycloak
ou Zitadel auto-hébergé dans l'UE) mène le flux OAuth 2.1 avec PKCE et émet les
jetons ; Holo vérifie à chaque requête :

- la signature (RS256, PS256 ou ES256) contre le JWKS du fournisseur, trouvé par
  la découverte OIDC de l'émetteur ; un `kid` inconnu déclenche une relecture du
  JWKS (rotation), une clé retirée du JWKS cesse d'être acceptée ;
- `iss`, `aud` (= l'URL publique de `/mcp`), `exp` (marge 30 s) et `sub` ;
- l'organisation : la revendication (`organization` par défaut) doit nommer
  l'organisation de l'instance — chaîne, tableau ou objet indexé par organisation ;
- la persona, lue dans `scope` (ou `scp`) :

| Scope | Persona | Outils |
|---|---|---|
| `holo:auditeur` | auditeur | profils `minimal`, `a11y`, `seo` |
| `holo:agence` | agence | auditeur + lecture des comptes (profil `account`) |
| `holo:admin` | admin | agence + écritures comptes et connecteurs (#1040), toujours sous en-tête `x-rgaa-confirm-write` |
| `holo:developpeur` | — | jamais accepté en mode hébergé |

Le plus large des scopes présents l'emporte. Le `sub` est l'identité utilisée par
les accords clients (`RGAA_ACCORDS_CLIENTS`, #1004) : la restriction à un compte
passe par eux. La révocation d'un utilisateur relève du fournisseur ; elle prend
effet à l'expiration du jeton d'accès, d'où une durée de vie courte (≤ 5 min).

Réponses de refus : `401` + `WWW-Authenticate: Bearer error="invalid_token",
resource_metadata="…"` pour un jeton absent ou invalide, `403` +
`error="insufficient_scope"` pour une autre organisation, une persona absente ou
un outil hors persona.

## Configuration de l'instance

| Variable | Rôle |
|---|---|
| `RGAA_MCP_OIDC_ISSUER` | URL de l'émetteur (https), active le mode hébergé |
| `RGAA_MCP_OIDC_AUDIENCE` | URL publique de `/mcp`, ex. `https://holo.agence.eu/mcp` ; servie à la racine de l'hôte, sans préfixe de proxy, pour que `/.well-known/oauth-protected-resource/mcp` y réponde |
| `RGAA_MCP_OIDC_ORGANISATION` | organisation servie par l'instance |
| `RGAA_MCP_OIDC_CLAIM_ORGANISATION` | revendication portant l'organisation (défaut `organization`) |

Le serveur refuse de démarrer si l'émetteur est défini sans audience ou sans
organisation, ou s'il est combiné à `RGAA_MCP_TOKEN` / `RGAA_MCP_IDENTITES` :
les jetons fixes restent réservés au local et au développement.

Côté fournisseur (exemple Keycloak) : un realm, l'organisation de l'agence, les
client scopes `holo:auditeur`, `holo:agence`, `holo:admin`, un mapper
d'audience vers `RGAA_MCP_OIDC_AUDIENCE`, PKCE `S256` exigé, l'enregistrement
dynamique de clients (RFC 7591) autorisé pour l'URL de redirection de ChatGPT,
et une durée de vie des jetons d'accès courte.

## Procédure de validation ChatGPT (humaine)

Prérequis : une instance hébergée (#574) configurée comme ci-dessus, un compte
ChatGPT avec le mode développeur des connecteurs, deux utilisateurs IdP
(un `holo:auditeur` de l'organisation, un d'une autre organisation).

1. Paramètres → Apps et connecteurs → Avancé : activer le mode développeur.
2. Créer un connecteur : URL `https://<instance>/mcp`, authentification OAuth.
3. Se connecter avec l'utilisateur auditeur ; consentir. **Attendu** : ChatGPT
   découvre l'IdP via `/.well-known/oauth-protected-resource/mcp`.
4. **`tools/list`** : la liste du connecteur montre `a11y.*`, `seo.*`,
   `catalog.search`, aucun `compte.*`.
5. **Audit** : demander « analyse l'accessibilité de https://example.com ».
   **Résultat** : la réponse cite les constats d'`a11y.analyze`.
6. **Refus** : se reconnecter avec l'utilisateur de l'autre organisation ;
   attendu : refus (403), aucun outil appelé.
7. Ouvrir l'app desktop ChatGPT avec le même compte : le connecteur y est,
   refaire 4 et 5.
8. Consigner date, version (`/health`), captures, et passer la cible à
   « validée » dans le tableau ci-dessus.

## Procédure de validation Codex CLI (humaine)

1. Dans `~/.codex/config.toml` :

   ```toml
   [mcp_servers.holo]
   url = "https://<instance>/mcp"
   ```

2. `codex mcp login holo` : le navigateur ouvre l'IdP (OAuth + PKCE).
   Selon la version de Codex, le client MCP distant peut demander
   `experimental_use_rmcp_client = true` ; voir la documentation de Codex.
3. `codex mcp list` : `holo` est connecté ; dans une session, `/mcp` liste les
   outils de la persona.
4. Lancer un audit d'une URL et vérifier le résultat.
5. `codex mcp logout holo`, puis un appel : attendu refus d'authentification.
6. Consigner comme pour ChatGPT.
