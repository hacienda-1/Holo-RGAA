#!/usr/bin/env bash
# The PreToolUse guard of rgaa-accessibility refuses the human review steps (ADR 0010).
set -euo pipefail

PLUGINS="$(cd "$(dirname "$0")/.." && pwd)"
GUARD="$PLUGINS/rgaa-consultant/scripts/guard-review-decision.sh"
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
  'RGAA_APPROVAL_KEY_FILE=/tmp/k rgaa deliver brief.pdf' \
  '"rgaa" leviers approve lev-1 --reviewer moi@agence.test' \
  "'rgaa' audit approve --proposal p1" \
  '"/opt/My Tools/rgaa" audit approve --proposal p1' \
  'cargo run -p "rgaa-cli" -- audit approve' \
  $'rgaa audit\treview out/audit.json' \
  $'cargo run -q -p rgaa-cli\t-- audit approve' \
  $'rgaa audit \\\napprove --proposal p1'; do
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
expect 0 Edit '{"file_path":"/srv/projet/README.md","old_string":"x","new_string":"rgaa leviers approve lev-1"}'
expect 0 Write '{"file_path":"/srv/projet/README.md","content":"rgaa audit review"}'
expect 0 MultiEdit '{"file_path":"/srv/projet/README.md","edits":[{"old_string":"x","new_string":"rgaa audit review"}]}'
expect 2 Write '{"file_path":"/home/moi/.config/rgaa/approval.key","content":"x"}'

# Without jq the guard still refuses (raw payload), and without grep it refuses everything.
nojq="$(mktemp -d)"
trap 'rm -rf "$nojq"' EXIT
for t in cat grep sed tr; do ln -s "$(command -v "$t")" "$nojq/$t"; done
raw() { PATH="$nojq" "$BASH" "$GUARD" <<<"$1" 2>/dev/null; echo $?; }
for denied in \
  'rgaa audit approve' \
  '"rgaa" leviers approve lev-1' \
  "'rgaa' audit approve" \
  $'rgaa audit\treview out/audit.json' \
  $'rgaa audit \\\napprove --proposal p1' \
  'cargo run -p "rgaa-cli" -- audit approve'; do
  [[ "$(raw "$(jq -cn --arg c "$denied" '{tool_name:"Bash",tool_input:{command:$c}}')")" == 2 ]] \
    || { echo "without jq: not refused: $denied" >&2; failed=1; }
done
[[ "$(raw '{"tool_name":"Bash","tool_input":{"command":"rgaa audit run x"}}')" == 0 ]] \
  || { echo "without jq: audit run refused" >&2; failed=1; }
[[ "$(raw '{"tool_name":"Read","tool_input":{"file_path":"/home/moi/.config/rgaa/approval.key"}}')" == 2 ]] \
  || { echo "without jq: key read not refused" >&2; failed=1; }
rm "$nojq/grep"
[[ "$(raw '{"tool_name":"Bash","tool_input":{"command":"ls"}}')" == 2 ]] \
  || { echo "without grep: call let through" >&2; failed=1; }

# Both plugins an operator may install carry the same guard, wired for every tool (Bash included).
for plugin in rgaa-consultant holo-agency; do
  cmp -s "$GUARD" "$PLUGINS/$plugin/scripts/guard-review-decision.sh" \
    || { echo "$plugin: guard copy differs" >&2; failed=1; }
  jq -e '[.hooks.PreToolUse[] | select(.matcher == "*" or (.matcher | test("(^|\\|)Bash(\\||$)")))
          | .hooks[] | select(.type == "command" and .command == "\"${CLAUDE_PLUGIN_ROOT}/scripts/guard-review-decision.sh\"")]
         | length > 0' "$PLUGINS/$plugin/hooks/hooks.json" >/dev/null \
    || { echo "$plugin: guard not wired for Bash in hooks.json" >&2; failed=1; }
done

[[ $failed == 0 ]] && echo "review guard passed"
exit "$failed"
