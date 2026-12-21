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

## Dépendances

#568, #996, #1003, #1018, #1037, #1041, #1045.

