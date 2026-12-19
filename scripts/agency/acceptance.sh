#!/usr/bin/env bash
set -euo pipefail

# Deterministic acceptance ledger; product calls remain gated until dependency PRs merge.
output=${1:-acceptance-record.json}
cat > "$output" <<'JSON'
{
  "scenario": "france-first-agency",
  "fixture_mode": true,
  "network": false,
  "real_client_data": false,
  "accounts": ["client-a-fixture", "client-b-fixture"],
  "steps": [
    {"name":"install-holo-agency", "status":"blocked", "reason":"requires #1018"},
    {"name":"client-account-and-assets", "status":"blocked", "reason":"requires #1015"},
    {"name":"consented-read-only-context", "status":"blocked", "reason":"requires #1014"},
    {"name":"rgaa-106-criteria-run-and-retention", "status":"blocked", "reason":"requires #1016, #1022"},
    {"name":"rgesn-and-seo-collection", "status":"blocked", "reason":"requires #1013, #1020, #1023"},
    {"name":"evidence-verification-and-brief", "status":"blocked", "reason":"requires #1015, #1019"},
    {"name":"scheduled-account-scoped-monitoring", "status":"blocked", "reason":"requires #1017, #1021"},
    {"name":"skill-evaluator-distribution-gates", "status":"blocked", "reason":"requires #1024"}
  ],
  "host_matrix": "docs/agency/host-matrix.md",
  "outputs_retained": ["acceptance-record.json"]
}
JSON
printf 'Acceptance record written: %s\n' "$output"
printf 'Product execution is explicitly gated until dependencies merge.\n'
