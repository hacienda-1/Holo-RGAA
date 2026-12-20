#!/usr/bin/env bash
# Tier 2 SkillEvaluator : recouvrement sémantique du catalogue de la suite Holo
# (issue #1005, AC3 — « Tier 2 checks the Holo skill catalog for semantic
# overlap before release »).
#
# Appelé par .github/workflows/skill-checks.yml (job tier2-catalog) et par la
# porte de release .github/workflows/release.yml (job skill-tier2).
#
# Nécessite une clé de fournisseur (embeddings + chat) via NVIDIA_API_KEY et
# SKILL_EVAL_LLM_PROVIDER (défaut nv_build). Sans clé, le script écrit sa
# trace d'arrêt et sort proprement (0) : même convention que
# tools/calibration promote.py dans judge-promotion.yml — un secret de CI
# absent est une décision d'exploitation, pas une régression de skills.
#
# Avec clé :
#   1. assemble la collection de toutes les skills du dépôt (une copie par
#      skill, nommée <plugin>-<skill> pour l'unicité) ;
#   2. construit le catalogue d'embeddings avec
#      `skillevaluator similarity-check --save-catalog` ;
#   3. passe chaque skill au `skillevaluator tier2 --catalog` — le verdict
#      bloquant (code 1 sur trouvaille HIGH/CRITICAL) vient de là ;
#   4. écrit evals-metadata.json (version de l'évaluateur, commit,horodatage)
#      à côté des rapports, pour l'AC5.
#
# Usage local : NVIDIA_API_KEY=... SKILL_EVAL_LLM_PROVIDER=nv_build \
#   bash scripts/run-tier2-catalog.sh
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${SKILLEVALUATOR_BIN:-skillevaluator}"
OUT="${TIER2_OUTPUT:-$REPO_ROOT/eval-reports/tier2}"
REPORT_FORMATS="cli,json"

write_metadata() {
  local tier="$1" status="$2" version commit commit_json
  version="$("$BIN" --version 2>/dev/null | head -1 || echo "inconnu")"
  commit="$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || echo "")"
  if [ -n "$commit" ]; then commit_json="\"$commit\""; else commit_json="null"; fi
  mkdir -p "$OUT"
  cat > "$OUT/evaluator-metadata.json" <<EOF
{
  "tier": $tier,
  "status": "$status",
  "evaluator": {"name": "skillevaluator", "version_line": "$version"},
  "provider": "${SKILL_EVAL_LLM_PROVIDER:-nv_build}",
  "repository_commit": $commit_json,
  "recorded_at_utc": "$(date -u +%FT%TZ)",
  "client_data": false
}
EOF
}

if [ -z "${NVIDIA_API_KEY:-}" ]; then
  echo "::notice::Tier 2 ignoré : aucun secret NVIDIA_API_KEY configuré (embeddings + chat requis)."
  echo "Tier 2 ignoré : aucune clé de fournisseur — les gardes sans clé (couverture, hygiène des jeux) ont déjà tourné."
  write_metadata 2 "skipped-no-provider-key"
  exit 0
fi

export SKILL_EVAL_LLM_PROVIDER="${SKILL_EVAL_LLM_PROVIDER:-nv_build}"
mkdir -p "$OUT"

# 1. Collection de la suite : une copie par skill, nommée <plugin>-<skill>.
COLLECTION="$OUT/collection"
rm -rf "$COLLECTION"
mkdir -p "$COLLECTION"
skill_count=0
for skill_md in "$REPO_ROOT"/rgaa-rs/plugins/*/skills/*/SKILL.md; do
  [ -f "$skill_md" ] || continue
  skill_dir="$(dirname "$skill_md")"
  plugin_dir="$(dirname "$(dirname "$skill_dir")")"
  plugin="$(basename "$plugin_dir")"
  skill="$(basename "$skill_dir")"
  cp -r "$skill_dir" "$COLLECTION/$plugin-$skill"
  skill_count=$((skill_count + 1))
done
if [ "$skill_count" -eq 0 ]; then
  echo "::error::Tier 2 : aucune skill trouvée sous rgaa-rs/plugins/*/skills" >&2
  write_metadata 2 "error-no-skills"
  exit 1
fi
echo "Collection Tier 2 : $skill_count skills dans $COLLECTION"

# 2. Catalogue d'embeddings de la suite. Les trouvailles de recouvrement de
# cette étape sont rapportées (advisory) ; le verdict bloquant est celui du
# tier2 par skill ci-dessous. Un catalogue absent est une échec franche.
CATALOG="$OUT/skill-catalog.json"
rm -f "$CATALOG"
sim_status=0
"$BIN" similarity-check "$COLLECTION" --type skill --save-catalog "$CATALOG" \
  -r "$REPORT_FORMATS" -o "$OUT/similarity" || sim_status=$?
if [ ! -f "$CATALOG" ]; then
  echo "::error::Tier 2 : le catalogue n'a pas été construit (similarity-check a échoué, code $sim_status)" >&2
  write_metadata 2 "error-catalog-build"
  exit 1
fi
if [ "$sim_status" -ne 0 ]; then
  echo "::warning::similarity-check a rendu un code $sim_status (recouvrements au-dessus du seuil ?) — catalogue construit, verdict par skill ci-dessous."
fi

# 3. Verdict bloquant par skill contre le catalogue (exit 1 sur HIGH/CRITICAL).
failures=0
for skill_md in "$REPO_ROOT"/rgaa-rs/plugins/*/skills/*/SKILL.md; do
  [ -f "$skill_md" ] || continue
  skill_dir="$(dirname "$skill_md")"
  plugin_dir="$(dirname "$(dirname "$skill_dir")")"
  name="$(basename "$plugin_dir")-$(basename "$skill_dir")"
  echo "== tier2 $name"
  if ! "$BIN" tier2 "$COLLECTION/$name" --catalog "$CATALOG" -r "$REPORT_FORMATS" -o "$OUT/tier2/$name"; then
    echo "::error::Tier 2 : recouvrement bloquant pour $name (voir $OUT/tier2/$name)"
    failures=$((failures + 1))
  fi
done

write_metadata 2 "$([ "$failures" -eq 0 ] && echo passed || echo failed)"
if [ "$failures" -gt 0 ]; then
  echo "::error::Tier 2 : $failures skill(s) avec un recouvrement bloquant" >&2
  exit 1
fi
echo "Tier 2 OK : $skill_count skills sans recouvrement bloquant ; rapports dans $OUT"
