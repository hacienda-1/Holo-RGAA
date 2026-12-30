#!/usr/bin/env bash
set -euo pipefail
# The contract checks use Python assertions; never let PYTHONOPTIMIZE turn them off.
unset PYTHONOPTIMIZE

# Deterministic acceptance ledger; product calls remain gated until dependency PRs merge.
repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
output=${1:-acceptance-record.json}
case $output in
  /*) output_path=$output ;;
  *) output_path=$repo_root/$output ;;
esac
outputs_retained=$(OUTPUT_PATH=$output_path python3 -c 'import json, os; print(json.dumps([os.environ["OUTPUT_PATH"]]))')

# Distribution contracts (#1018,livré) : vérifier réellement, sans réseau, les
# manifestes de plugin, les versions et les cibles de package Desktop. Échec
# explicite si l'un des contrats manque ou échoue : jamais de « verified » usurpé.
(cd "$repo_root" && python3 scripts/check-holo-agency-contract.py >/dev/null \
  && bash scripts/test-pack-mcpb.sh >/dev/null) || {
    printf 'ERREUR : contrats de distribution Holo Agency en échec ; aucun registre n’est écrit\n' >&2
    exit 1
  }

cat > "$output_path" <<JSON
{
  "scenario": "france-first-agency",
  "fixture_mode": true,
  "network": false,
  "real_client_data": false,
  "accounts": ["client-a-fixture", "client-b-fixture"],
  "steps": [
    {"name":"install-holo-agency", "status":"blocked", "reason":"requires clean-host install and host validation"},
    {"name":"client-account-and-assets", "status":"blocked", "reason":"requires #1015"},
    {"name":"consented-read-only-context", "status":"blocked", "reason":"requires #1014"},
    {"name":"rgaa-106-criteria-run-and-retention", "status":"blocked", "reason":"requires #1016, #1022"},
    {"name":"rgesn-and-seo-collection", "status":"blocked", "reason":"requires #1013, #1020, #1023"},
    {"name":"evidence-verification-and-brief", "status":"blocked", "reason":"requires #1015, #1019"},
    {"name":"scheduled-account-scoped-monitoring", "status":"blocked", "reason":"requires #1017, #1021"},
    {"name":"skill-evaluator-distribution-gates", "status":"blocked", "reason":"requires #1024"}
  ],
  "host_matrix": "docs/agency/host-matrix.md",
  "distribution_contract": {
    "status": "verified",
    "checks": [
      "scripts/check-holo-agency-contract.py",
      "scripts/test-pack-mcpb.sh"
    ]
  },
  "outputs_retained": $outputs_retained
}
JSON
printf 'Acceptance record written: %s\n' "$output_path"
printf 'Product execution is explicitly gated until dependencies merge.\n'
