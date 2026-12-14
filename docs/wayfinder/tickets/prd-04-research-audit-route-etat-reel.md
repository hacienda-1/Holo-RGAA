# État réel de la route /audit de rgaa-api à HEAD

- Label: `wayfinder:research` (AFK)
- Status: closed · Assignee: research agent
- Historical blocker: capacité d'exécution (lot A2), resolved in code by `master` `430801a9` (2026-12-11); see dated reconciliation below.
- Blocked by: (none — frontier)

## Question

À HEAD, la route `/audit` de `rgaa-api` est-elle authentifiée, ouverte au réseau (écoute par défaut), et protégée contre les adresses privées (SSRF) ? Lire le code et les tests existants, écrire le test minimal qui le prouve sans l'exécuter contre un tiers.

## Context

Le CORS est maintenant fermé par défaut ; l'écoute par défaut est toujours 0.0.0.0:3000 et `/audit` semble hors des couches d'auth (`lib.rs`). Écrire dans `research/prd-04-audit-route.md` ; ne modifier aucun code.

## Answer (to record on resolution)

Resolution comment + context pointer in the map's Decisions-so-far.

## Resolution (closed)

- Écoute par défaut : 0.0.0.0:3000 (`rgaa-api/src/main.rs:98`).
- POST /audit et GET /audit/:id : NON authentifiés, NON soumis à la licence (`lib.rs:269-277`).
- SSRF : aucun filtre IP privée/loopback/lien-local/métadonnées dans api, orchestrator ni core (0 occurrence).
- `POST /v1/batches` : auth présente mais pas de validation d'hôte (`batch.rs:572`).
- Tests : aucun test /audit côté rgaa-api ; aucun test SSRF dans le workspace.
- Test minimal CA-14 (auth 401 + cibles internes refusées) proposé, non écrit.
- Détail : `docs/wayfinder/research/prd-04-audit-route.md`.

## Rapprochement sur master (2026-12-11)

La résolution ci-dessus décrit un ancien état du code et ne doit plus servir de constat courant. Vérifié sur le snapshot applicatif `master` `430801a93355c2ea9277cd544462526d5504c592` :

- `rgaa-api/src/main.rs` : `LISTEN_ADDR` vaut `127.0.0.1:3000` par défaut ; une surcharge reste possible.
- `rgaa-api/src/lib.rs` : `/audit` et `/audit/:id` passent par `auth_middleware`.
- `rgaa-api/src/routes.rs` et `rgaa-orchestrator/src/egress.rs` : `run_audit` valide l'URL ; `rgaa-api/src/batch.rs` applique la même validation à chaque URL de batch.
- `plugins/rgaa-consultant/.mcp.json` expose `rgaa-mcp` en stdio, pas `rgaa-api`.
- Depuis la vérification précédente `6f276184`, #785 ajoute `compte_id` aux requêtes et à la persistance d'audit/bundle/batch dans `routes.rs`, `batch.rs` et le pipeline; `main.rs`, l'authentification, la validation d'URL et `.mcp.json` restent inchangés. Cela ne valide pas le comportement des redirections/DNS en exécution.
- Le contrôle de sécurité A2 décrit par cette recherche est livré pour l'URL initiale au niveau de l'application. Ce filtre ne couvre pas les redirections ni les sous-ressources : une page publique peut rediriger ou charger une ressource privée, et le navigateur peut tenter la connexion avant que le contrôle de l'URL finale écarte la capture. Une règle d'egress réseau en production est requise pour bloquer ces destinations; ce contrôle et la sécurité face aux résolutions DNS changeantes n'ont pas été validés en exécution dans cette revue.
- Le test minimal proposé ci-dessus est historique ; les tests présents dans le code doivent être relus si une preuve d'exécution est requise.
La tête actuelle de `master`, `e59a6c7b` (#838), ne modifie que `scripts/smoke-mcp-http.sh`; les constats applicatifs de ce ticket restent inchangés.
