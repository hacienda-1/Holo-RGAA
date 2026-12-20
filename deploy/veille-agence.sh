#!/bin/sh
set -eu

: "${RGAA_API_URL:?RGAA_API_URL is required}"
: "${RGAA_API_KEY:?RGAA_API_KEY is required}"

limit=${RGAA_VEILLE_LIMIT:-1000}
accounts=$(curl --fail --silent --show-error \
  -H "Authorization: Bearer $RGAA_API_KEY" \
  "$RGAA_API_URL/v1/comptes?limit=$limit")

printf '%s\n' "$accounts" | jq -e 'type == "array"' >/dev/null
printf '%s\n' "$accounts" | jq -r '.[].id' | while IFS= read -r account_id; do
  if ! urls=$(curl --fail --silent --show-error \
    -H "Authorization: Bearer $RGAA_API_KEY" \
    "$RGAA_API_URL/v1/comptes/$account_id/actifs" \
    | jq -ce '[.[] | select(.type_actif == "url") | .valeur]'); then
    printf 'veille: unable to load assets for account %s; continuing\n' "$account_id" >&2
    continue
  fi
  [ "$(printf '%s' "$urls" | jq 'length')" -gt 0 ] || continue
  batch_id="veille-$account_id-$(date -u +%F)"
  if ! curl --fail --silent --show-error -X POST \
    -H "Authorization: Bearer $RGAA_API_KEY" \
    -H 'Content-Type: application/json' \
    -d "$(jq -cn --arg batch_id "$batch_id" --arg compte_id "$account_id" --argjson urls "$urls" '{batch_id: $batch_id, compte_id: $compte_id, urls: $urls}')" \
    "$RGAA_API_URL/v1/batches" >/dev/null; then
    printf 'veille: batch submission failed for account %s; continuing\n' "$account_id" >&2
    continue
  fi
done
