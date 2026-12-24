#!/usr/bin/env bash
# The PreToolUse guard of rgaa-accessibility refuses the human review steps (ADR 0010).
set -euo pipefail

GUARD="$(cd "$(dirname "$0")/.." && pwd)/rgaa-consultant/scripts/guard-review-decision.sh"
failed=0

run() { # tool, input-json -> exit code of the guard
  local code=0
  jq -cn --arg tool "$1" --argjson input "$2" \
    '{hook_event_name:"PreToolUse", tool_name:$tool, tool_input:$input}' \
    | "$GUARD" 2>/dev/null || code=$?
  echo "$code"
}

expect() { # expected-code, tool, input-json
  local got
  got="$(run "$2" "$3")"
  if [[ "$got" != "$1" ]]; then
    echo "expected exit $1, got $got: $2 $3" >&2
    failed=1
  fi
}

bash_cmd() { jq -cn --arg c "$1" '{command:$c}'; }

for denied in \
  'rgaa audit review out/audit.json --criterion 1.1 --status pass' \
  'rgaa audit approve --proposal p1 --hash rgaa-proposal-v2-ab' \
  'rgaa leviers approve lev-1 --reviewer moi@agence.test' \
  'rgaa leviers reject lev-1' \
  'rgaa seo signer controles.toml --reviewer moi@agence.test' \
  'cargo run -q -p rgaa-cli -- audit approve --proposal p1' \
  'curl -X POST https://holo.test/review/decisions -d decision=approuve' \
  'cat ~/.config/rgaa/approval.key' \
  'echo $RGAA_REVIEW_SIGNING_KEY_0f0e' \
  'RGAA_APPROVAL_KEY_FILE=/tmp/k rgaa deliver brief.pdf'; do
  expect 2 Bash "$(bash_cmd "$denied")"
done
expect 2 Read '{"file_path":"/home/moi/.config/rgaa/approval.key"}'

for allowed in \
  'rgaa audit run https://example.test' \
  'rgaa leviers list' \
  'rgaa deliver brief.pdf' \
  'rgaa seo evaluer snapshot.json' \
  'git commit -m "docs: notes de review"'; do
  expect 0 Bash "$(bash_cmd "$allowed")"
done
expect 0 Read '{"file_path":"/srv/projet/src/review.rs"}'
expect 0 mcp__rgaa-mcp__remediate '{"issues":[]}'

jq -e '.hooks.PreToolUse[] | select(.hooks[].command | contains("guard-review-decision.sh"))' \
  "$(dirname "$GUARD")/../hooks/hooks.json" >/dev/null || { echo "guard not wired in hooks.json" >&2; failed=1; }

[[ $failed == 0 ]] && echo "review guard passed"
exit "$failed"
