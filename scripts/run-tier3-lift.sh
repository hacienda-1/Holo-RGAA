#!/usr/bin/env bash
# Tier 3 SkillEvaluator : apport mesuré avec/sans skill sur les tâches fictives
# des comptes dorés (issue #1005, AC4 — « Tier 3 runs non-blocking lift
# evaluations on fictional golden-account tasks with and without the skill »).
#
# Appelé par .github/workflows/skill-checks.yml (job tier3-lift,
# continue-on-error) et par la porte de release .github/workflows/release.yml
# (job skill-tier3, également non bloquant — ADR 0006).
#
# Déroulé :
#   1. construit les jeux de données par skill depuis evals/tasks/golden-accounts.json
#      (fixtures fictives uniquement — les gardes sans clé de
#      scripts/check-eval-datasets.py en assurent l'hygiène) ;
#   2. valide le contrat Tier 3 de chaque jeu avec `skillevaluator tier3
#      validate --strict` — cette étape ne nécessite aucune clé et échoue le
#      script si le contrat de données est rompu ;
#   3. sans clé de fournisseur (NVIDIA_API_KEY), s'arrête proprement (0) en
#      laissant sa trace ; avec clé, lance `skillevaluator tier3 evaluate`
#      (Docker, agent opencode de NVIDIA Build) avec et sans skill sur chaque
#      jeu, puis rend le compteur d'échecs (le job CI reste non bloquant).
#
# Usage local : NVIDIA_API_KEY=... bash scripts/run-tier3-lift.sh
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${SKILLEVALUATOR_BIN:-skillevaluator}"
OUT="${TIER3_OUTPUT:-$REPO_ROOT/eval-reports/tier3}"

write_metadata() {
  local status="$1" version commit commit_json
  version="$("$BIN" --version 2>/dev/null | head -1 || echo "inconnu")"
  commit="$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || echo "")"
  if [ -n "$commit" ]; then commit_json="\"$commit\""; else commit_json="null"; fi
  mkdir -p "$OUT"
  cat > "$OUT/evaluator-metadata.json" <<EOF
{
  "tier": 3,
  "status": "$status",
  "evaluator": {"name": "skillevaluator", "version_line": "$version"},
  "provider": "${SKILL_EVAL_LLM_PROVIDER:-nv_build}",
  "repository_commit": $commit_json,
  "recorded_at_utc": "$(date -u +%FT%TZ)",
  "client_data": false
}
EOF
}

mkdir -p "$OUT"
STAGING="$(mktemp -d "${TMPDIR:-/tmp}/tier3-skills.XXXXXX")"
trap 'rm -rf "$STAGING"' EXIT

# 1. Jeux de données par skill (aucune clé requise).
echo "== Construction des jeux Tier 3 depuis evals/tasks/golden-accounts.json"
python3 "$REPO_ROOT/scripts/build-tier3-datasets.py" --repo-root "$REPO_ROOT" --staging "$STAGING/skills"

# 2. Contrat Tier 3 de chaque jeu (sans clé ; `--strict` traite les avis en échec).
validate_failures=0
for skill_dir in "$STAGING"/skills/*/; do
  [ -d "$skill_dir" ] || continue
  name="$(basename "$skill_dir")"
  echo "== tier3 validate $name"
  if ! "$BIN" tier3 validate "$skill_dir" --strict; then
    echo "::error::Tier 3 : contrat de jeu rompu pour $name"
    validate_failures=$((validate_failures + 1))
  fi
done
if [ "$validate_failures" -gt 0 ]; then
  write_metadata "error-dataset-contract"
  echo "::error::Tier 3 : $validate_failures jeu(x) invalide(s)" >&2
  exit 1
fi

# 3. Apport mesuré avec/sans skill — clé de fournisseur requise.
if [ -z "${NVIDIA_API_KEY:-}" ]; then
  echo "::notice::Tier 3 (évaluation en direct) ignoré : aucun secret NVIDIA_API_KEY configuré."
  echo "Contrat des jeux validé ; l'évaluation en direct (Docker + fournisseur) attend une clé."
  write_metadata "validated-no-provider-key"
  exit 0
fi

export SKILL_EVAL_LLM_PROVIDER="${SKILL_EVAL_LLM_PROVIDER:-nv_build}"
RESULTS="$OUT/results"
mkdir -p "$RESULTS"
eval_failures=0
for skill_dir in "$STAGING"/skills/*/; do
  [ -d "$skill_dir" ] || continue
  name="$(basename "$skill_dir")"
  echo "== tier3 evaluate $name (avec et sans skill)"
  if ! "$BIN" tier3 evaluate "$skill_dir" \
    --agents opencode --env-mode docker --progress plain \
    --results-dir "$RESULTS/$name"; then
    echo "::warning::Tier 3 : l'évaluation en direct de $name n'a pas abouti (non bloquant)"
    eval_failures=$((eval_failures + 1))
  fi
done

write_metadata "$([ "$eval_failures" -eq 0 ] && echo completed || echo "completed-with-failures")"
echo "Tier 3 : $eval_failures évaluation(s) en direct en échec ; résultats dans $RESULTS"
[ "$eval_failures" -eq 0 ]