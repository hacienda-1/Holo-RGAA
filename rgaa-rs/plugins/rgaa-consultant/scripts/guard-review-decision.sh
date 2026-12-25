#!/usr/bin/env bash
# PreToolUse: refuse any tool call through which the agent would produce a review
# decision or an approval, or reach the reviewer's key (ADR 0010, R7, V-6).
# Defence in depth only: the trust boundary stays the reviewer key and the
# personal review session, which the agent never holds.
# shortcut: matches the literal command text, so an obfuscated command (shell
# variables, base64) gets through. Static parsing cannot resolve these forms;
# the reviewer key and personal session remain the trust boundary.
# Shipped twice (rgaa-accessibility and holo-agency); plugins/tests/review-guard.sh keeps the copies identical.
set -uo pipefail

deny() {
  echo "Refusé : une décision de revue ou une approbation est un acte du relecteur humain, jamais de l'agent (ADR 0010). Demandez au relecteur de la poser sur la page de revue ou avec sa propre clé." >&2
  exit 2
}

# True on a match, and on a grep failure (exit >1): an error refuses, never lets through.
hits() {
  grep -Eq -- "$1" <<<"$2"
  [[ $? -ne 1 ]]
}

# A payload that cannot be read is refused, never let through.
payload="$(cat)" || deny

# Human steps of the CLI: `rgaa audit review|approve`, `rgaa leviers approve|reject`,
# `rgaa seo signer`, directly or through `cargo run -p rgaa-cli --`.
step='((audit|leviers|seo)[[:space:]]+)?(approve|reject|review|signer)([^[:alnum:]_-]|$)'
cli="rgaa(-cli)?([[:space:]]+-[^[:space:]]+)*[[:space:]]+$step"
cargo="rgaa-cli.*[[:space:]]--[[:space:]]+$step"
# The reviewer's keys and the signed-decision route.
secret='RGAA_APPROVAL_KEY_FILE|RGAA_REVIEW_SIGNING_KEY|approval\.key|/review/decisions'

if ! command -v jq >/dev/null 2>&1; then
  # Without jq, match the raw payload once the escapes that matter are undone
  # (continuation, tab, newline, quotes). Stricter than with jq on purpose:
  # without a parser, written file contents cannot be told from a command.
  raw="$(sed -e 's/\\\\\\n//g' -e 's/\\[tnr]/ /g' -e 's/\\"//g' <<<"$payload" | tr -d "\"'")" || deny
  hits "$cli|$cargo|$secret" "$raw" && deny
  exit 0
fi

tool="$(jq -r '.tool_name // empty' <<<"$payload")" || deny
if [[ "$tool" == "Bash" ]]; then
  # Decoded command, with line continuations joined and shell quotes dropped,
  # so `"rgaa" audit\<newline>approve` reads as `rgaa audit approve`.
  text="$(jq -r '.tool_input.command // empty' <<<"$payload")" || deny
  text="$(sed -e ':a' -e '/\\$/{N;s/\\\n//;ba' -e '}' <<<"$text" | tr -d "\"'")" || deny
  hits "$cli|$cargo|$secret" "$text" && deny
else
  # Other tools only run a command through Bash: check where they read or
  # write, not the text they write (a README may document `rgaa leviers approve`).
  text="$(jq -r '.tool_input // {} | del(.content, .new_string, .old_string, .edits) | tostring' <<<"$payload")" || deny
  hits "$secret" "$text" && deny
fi
exit 0
