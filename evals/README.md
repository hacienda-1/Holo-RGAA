# Fixtures SkillEvaluator Tier 2 et Tier 3 (issue #1005)

Ces fixtures sont consommées par la CI — plus aucune entrée orpheline :

- `evals/catalog/plugins.toml` : la liste des racines de skills de la suite
  Holo (périmètre du Tier 2). `scripts/check-skill-eval-coverage.py` exige que
  chaque `rgaa-rs/plugins/*/skills` du dépôt y figure, et figure dans le
  workflow `skill-checks.yml` (Tier 1) ; un plugin oublié fait échouer la CI.
- `evals/tasks/golden-accounts.json` : six tâches fictives tirées des comptes
  dorés du corpus (`rgaa-rs/crates/rgaa-test-corpus/golden-accounts`).
  `scripts/build-tier3-datasets.py` les convertit en jeux `evals/evals.json`
  par skill (format `skill_name` + `evals` attendu par `skillevaluator
  tier3`), la fixture du compte étant placée dans `evals/files/` (staged dans
  `/workspace/input/` au bac à sable).
- `evals/environment/mcp_servers.toml` : déclaration d'environnement MCP au
  format SkillEvaluator (`[[mcp_servers]]`). Les tâches de lift évaluent des
  fixtures sans serveur MCP ; la déclaration reste la contract d'environnement
  pour les exécutions qui stagent l'espace de travail rgaa-rs.

## Jobs qui les consomment

| Job | Fichiers | Clé fournisseur | Bloquant |
| --- | --- | --- | --- |
| `skill-checks.yml` → `catalog-guards` | liste du catalogue, tâches, déclaration MCP | non | oui |
| `skill-checks.yml` → `tier2-catalog` | `catalog/plugins.toml` (collection assemblée depuis le dépôt) | oui (`NVIDIA_API_KEY`) | oui dès qu'il peut tourner |
| `skill-checks.yml` → `tier3-lift` | `tasks/golden-accounts.json`, fixtures du corpus | oui (`NVIDIA_API_KEY`) | non (`continue-on-error`) |
| `release.yml` → `skill-guards` / `skill-tier2` / `skill-tier3` | les mêmes, porte de publication | idem | idem |

Sans clé de fournisseur, les jobs Tier 2/3 s'arrêtent proprement (trace dans
`eval-reports/tier2/evaluator-metadata.json` et `eval-reports/tier3/evaluator-metadata.json`) : même convention que
`judge-promotion.yml`. Le contrat de données Tier 3 (`skillevaluator tier3
validate --strict`) est validé à chaque run, clé ou non.

## Aucune donnée client (AC5)

- `evals/tasks/golden-accounts.json` ne fait que référencer six comptes dorés
  du corpus ; les fixtures sont fictives par conception (domaines `.example`
  réservés, `account_id` explicites).
- `scripts/check-eval-datasets.py` (sans clé, à chaque PR et à chaque release)
  scanne `evals/` **et** les fixtures des comptes dorés contre la famille PII
  Tier 1 (e-mail, téléphone — formats français et US —, SSN, secrets) et
  vérifie le contrat des tâches et du fichier MCP.
- Les rapports d'évaluation portent `evaluator-metadata.json` : version de
  l'évaluateur, commit du dépôt, horodatage, `client_data: false`. Le workflow
  Tier 1 réutilisable enregistre lui-même l'image épinglée et le commit dans
  ses rapports. Les épingles SHA/digest du workflow et de l'image sont
  vérifiées par `scripts/check-skill-eval-coverage.py` (ADR 0006 : re-épincer
  à la main après relecture).

## Local

```bash
# Gardes sans clé
python3 scripts/check-skill-eval-coverage.py
python3 scripts/check-eval-datasets.py
python3 -m unittest discover -s scripts/tests -p 'test_build_tier3_datasets.py'

# Tier 3 sans clé : construit et valide les jeux (skillevaluator installé)
SKILLEVALUATOR_BIN=skillevaluator bash scripts/run-tier3-lift.sh

# Tier 2/3 avec clé (NVIDIA Build)
NVIDIA_API_KEY=... bash scripts/run-tier3-lift.sh
NVIDIA_API_KEY=... bash scripts/run-tier2-catalog.sh
```
