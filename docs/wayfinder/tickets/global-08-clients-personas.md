# GLOBAL-08 — Matrice clients, personas et distribution

Labels : `wayfinder:task`, `priority:P1`

## Problème

Claude Desktop Chat, Claude Code, Codex CLI/Desktop et ChatGPT/Codex desktop n’ont pas le même contrat de plugin, de transport ni de packaging. La documentation actuelle prouve des chemins partiels et laisse des cibles non validées.

## Critères d’acceptation

- matrice versionnée client × OS × persona × plugin × transport × auth ;
- Claude Desktop Chat validé via `.mcpb` ou configuration locale ;
- Claude Code validé via plugin/skills + stdio ;
- Codex CLI/Desktop validé via marketplace/configuration ;
- ChatGPT/Codex desktop validé séparément, sans supposer le contrat Claude ;
- package signé, versionné et vérifié par hash ;
- smoke test installation → tools/list → audit → résultat → erreur auth ;
- personas agence, auditeur, développeur et client final documentés.

## État au 31 décembre 2026 — [#1050](https://github.com/hacienda-1/Holo-RGAA/issues/1050)

La [matrice versionnée](../../distribution/matrice-clients.md#matrice) de
[#1214](https://github.com/hacienda-1/Holo-RGAA/pull/1214) détaille les OS,
paquets, transports et accès. Ses [quatre personas](../../distribution/matrice-clients.md#personas)
distinguent l’agence qui suit les comptes, l’auditeur qui examine les constats,
le développeur qui corrige le code et le client final qui reçoit le
[rapport](../../../rgaa-rs/crates/rgaa-report/src/lib.rs) et les preuves sans installer MCP.

| Canal | Capacité livrée | Validation restante |
|---|---|---|
| Claude Desktop Chat | [Extension MCPB](../../mcpb.md) ou configuration locale | Rejouer la [procédure](../../distribution/matrice-clients.md#claude-desktop-chat) sur Windows et macOS. Le test du paquet Linux ne valide pas l’application. |
| Claude Code | [Plugin et skills](../../../rgaa-rs/plugins/holo-agency), [installation des sources](../../../scripts/tests/install-plugin-sources.test.sh) et [serveur stdio](../../../rgaa-rs/crates/rgaa-mcp/tests/smoke_stdio.rs) testés séparément | Exécuter le [parcours Claude Code](../../distribution/matrice-clients.md#claude-code) depuis un skill. |
| Codex CLI et Codex Desktop | [Marketplace](../../../.agents/plugins/marketplace.json) ou configuration stdio | Consigner [deux essais distincts](../../distribution/matrice-clients.md#codex-cli-et-codex-desktop), même si la configuration est partagée. |
| ChatGPT web et application desktop, Codex CLI distant | [Serveur OAuth et tests OIDC](../../../rgaa-rs/crates/rgaa-mcp-http/tests/oidc.rs) de [#1216](https://github.com/hacienda-1/Holo-RGAA/pull/1216) | Exécuter les [procédures hébergées](../../connecteur-chatgpt-codex.md) sur une instance par agence (#574). Vérifier aussi le refus dans l’application ChatGPT. |

Les [décisions du 23 décembre](https://github.com/hacienda-1/Holo-RGAA/issues/1056#issuecomment-8004114298)
limitent la v1 hébergée à ChatGPT et Codex CLI. Les autres cibles, dont Codex
Desktop, sont **non validées** en hébergement. Les droits dépendent de
[l’organisation et des scopes](../../connecteur-chatgpt-codex.md#modèle-dautorisation).
Le profil développeur reste local.

Pour chaque essai, consigner date, OS, versions du client et du paquet ou
serveur, puis le résultat de chaque étape sur données fictives uniquement.
Le [test d’installation MCPB](../../../scripts/smoke-mcpb.py) enchaîne
`tools/list`, audit statique, résultat et refus de licence (`-32002`).
En hébergement, vérifier le refus HTTP (401 ou 403 selon le cas).
Sans preuve complète, le parcours reste `non_evalue`.

Le [workflow Release](../../../.github/workflows/release.yml) prévoit version,
SHA-256 et attestation de provenance. Reste à consigner la
[vérification du paquet publié](../../distribution/matrice-clients.md#paquet-signé-versionné-vérifié-par-hash).
La signature native `mcpb sign` reste à décider par le propriétaire du produit
(acquisition d’un certificat de signature de code).

## Dépendances

#568, #996, #1003, #1018, #1037, #1041, #1045.

