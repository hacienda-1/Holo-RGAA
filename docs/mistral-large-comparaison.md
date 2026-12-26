# Comparer des réglages Mistral Large sur un jeu de cas fixe

Protocole reproductible de l'issue #559 : rejouer les mêmes prompts RGAA avec
plusieurs configurations Mistral Large, puis comparer verdicts, paramètres
effectifs, tokens et latence. Code : `rgaa-rs/crates/rgaa-holo/src/trial.rs`,
lanceur : `rgaa-rs/crates/rgaa-holo/examples/mistral_trial.rs`.

## Principe

- **Jeu de cas fixe.** Le plan liste des cas (`id`, `criterion`, `prompt`).
  Chaque exécution les rejoue tous, à l'identique ; l'empreinte du prompt
  (`prompt_fingerprint`) est enregistrée avec chaque résultat pour le prouver.
- **Une exécution de référence, puis une par variante.** La référence
  (`baseline`) utilise l'environnement tel quel. Une variante surcharge
  **exactement une** variable `RGAA_LLM_*` : le plan est refusé sinon. Les
  variables de route (fournisseur, URL, clé, mode) ne sont pas surchargeables.
- **Mêmes validations qu'un audit.** Chaque configuration est résolue par
  `LlmSettings::from_env_with` : `RGAA_LLM_ENABLE_THINKING` reste refusé pour
  `mistral`, `reasoning_effort=none` aussi, etc. Une variante invalide arrête
  l'essai avant tout appel de cette exécution.
- **Résultats d'audit et diagnostics séparés.** `records.jsonl` contient,
  par cas et par exécution : verdict final, erreur éventuelle, modèle envoyé
  et paramètres effectifs (`provenance`), modèle déclaré par l'API
  (`served_model`), usage de tokens (`usage`, si l'API le fournit) et latence
  (`latency_ms`, tentatives comprises). Le texte de raisonnement n'y figure
  jamais.
- **Thinking facultatif et à rétention limitée.** Avec
  `"capture_thinking": true`, le raisonnement va dans `thinking.jsonl`, avec
  une date d'expiration (`expires_at_unix`, 24 h par défaut, réglable par
  `thinking_retention_hours`). Chaque lancement purge d'abord les entrées
  expirées du fichier. Ce fichier peut contenir des extraits des pages
  auditées : ne le partagez pas et supprimez-le une fois la comparaison faite.

## Plan d'exemple

```json
{
  "cases": [
    {"id": "img-alt", "criterion": "1.1",
     "prompt": "Critère 1.1. Page : <img src=\"logo.png\">. L'image porteuse d'information a-t-elle une alternative textuelle ?"},
    {"id": "titre", "criterion": "8.5",
     "prompt": "Critère 8.5. Page : <head></head>. La page a-t-elle un titre ?"}
  ],
  "variants": [
    {"label": "effort-low",  "set": {"RGAA_LLM_REASONING_EFFORT": "low"}},
    {"label": "effort-high", "set": {"RGAA_LLM_REASONING_EFFORT": "high"}},
    {"label": "temp-0.7",    "set": {"RGAA_LLM_TEMPERATURE": "0.7"}},
    {"label": "seed-42",     "set": {"RGAA_LLM_SEED": "42"}}
  ],
  "capture_thinking": false
}
```

Variables surchargeables : `RGAA_LLM_MODEL`, `RGAA_LLM_TEMPERATURE`,
`RGAA_LLM_TOP_P`, `RGAA_LLM_FREQUENCY_PENALTY`, `RGAA_LLM_PRESENCE_PENALTY`,
`RGAA_LLM_SEED`, `RGAA_LLM_MAX_TOKENS`, `RGAA_LLM_MAX_OUTPUT_TOKENS`,
`RGAA_LLM_REASONING_EFFORT`, `RGAA_LLM_RESPONSE_FORMAT`,
`RGAA_LLM_ENABLE_THINKING`. Pour faire varier `RGAA_LLM_TOP_P`, ne fixez pas
`RGAA_LLM_TEMPERATURE` dans la référence (les deux sont exclusifs).

## Vérification manuelle avec l'API Mistral

Les tests automatiques n'appellent jamais l'API (serveur HTTP local simulé).
Pour un essai réel, il faut une clé Mistral payante ; chaque cas coûte un
appel par exécution (2 cas × 5 exécutions = 10 appels dans l'exemple).

```bash
cd rgaa-rs
export RGAA_LLM_PROVIDER=mistral RGAA_LLM_MODEL=mistral-large-4
export RGAA_LLM_API_KEY=...            # ou MISTRAL_API_KEY
export RGAA_LLM_REASONING_EFFORT=medium RGAA_LLM_MAX_TOKENS=8192 RGAA_LLM_TIMEOUT_SECS=240
cargo run -p rgaa-holo --example mistral_trial -- plan.json essais/2026-12-25
```

À vérifier :

1. La sortie affiche une ligne par cas et par exécution (`run`, `case_id`,
   verdict, latence, tokens) ; `essais/…/plan.json` est la copie du plan.
2. Dans `records.jsonl`, `provenance.reasoning_effort` (ou le paramètre
   varié) diffère entre `baseline` et la variante, et rien d'autre ;
   `prompt_fingerprint` est identique pour un même `case_id`.
3. `usage.total_tokens` et `served_model` sont renseignés (l'API Mistral les
   renvoie) ; une valeur absente signifie que l'API ne l'a pas fournie.
4. Sans `capture_thinking`, aucun `thinking.jsonl` n'est créé. Avec, il
   existe, n'est jamais recopié dans `records.jsonl`, et ses entrées
   disparaissent au premier lancement après expiration.
5. Une variante `{"RGAA_LLM_REASONING_EFFORT": "none"}` est refusée avec
   `run \`…\`` dans le message, sans appel envoyé.

Repères mesurés sur Mistral Large 4 : `docs/llm-providers-measured.md`.
