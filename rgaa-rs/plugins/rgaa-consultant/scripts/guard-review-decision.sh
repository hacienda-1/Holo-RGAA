#!/usr/bin/env bash
# PreToolUse: refuse any tool call through which the agent would produce a review
# decision or an approval, or reach the reviewer's key (ADR 0010, R7, V-6).
# Defence in depth only: the trust boundary stays the reviewer key and the
# personal review session, which the agent never holds.
# shortcut: matches the payload text, so an obfuscated command (variables,
# base64) gets through; upgrade to a parsed command line if that ever matters.
set -u

payload="$(cat)"

# Human steps of the CLI: `rgaa audit review|approve`, `rgaa leviers approve|reject`,
# `rgaa seo signer`, directly or through `cargo run -p rgaa-cli --`.
step='((audit|leviers|seo)[[:space:]]+)?(approve|reject|review|signer)([^[:alnum:]_-]|$)'
cli="rgaa(-cli)?([[:space:]]+-[^[:space:]\"]+)*[[:space:]]+$step"
cargo="rgaa-cli[^\"]*[[:space:]]--[[:space:]]+$step"
# The reviewer's keys and the signed-decision route.
secret='RGAA_APPROVAL_KEY_FILE|RGAA_REVIEW_SIGNING_KEY|approval\.key|/review/decisions'

if grep -Eq -- "$cli|$cargo|$secret" <<<"$payload"; then
  echo "Refusé : une décision de revue ou une approbation est un acte du relecteur humain, jamais de l'agent (ADR 0010). Demandez au relecteur de la poser sur la page de revue ou avec sa propre clé." >&2
  exit 2
fi
exit 0
