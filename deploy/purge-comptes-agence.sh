#!/bin/sh
# Purge DC-12 des comptes d'une instance d'agence (#574) : appelle
# POST /v1/admin/comptes/purge. Essai à blanc par défaut, suppression avec --apply.
set -eu

apply=false
case "${1-}" in
  '') ;;
  --apply) apply=true ;;
  *) echo "usage: $0 [--apply]" >&2; exit 2 ;;
esac
[ "$#" -le 1 ] || { echo "usage: $0 [--apply]" >&2; exit 2; }

: "${RGAA_ADMIN_API_KEY:?RGAA_ADMIN_API_KEY is required}"
api_url=${RGAA_API_URL:-http://127.0.0.1:${API_PORT:?RGAA_API_URL or API_PORT is required}}

report=$(curl --fail --silent --show-error --max-time 120 -X POST \
  -H "Authorization: Bearer $RGAA_ADMIN_API_KEY" \
  -H 'Content-Type: application/json' \
  -d "{\"dry_run\": $([ "$apply" = true ] && echo false || echo true)}" \
  "$api_url/v1/admin/comptes/purge")

# Refuse de conclure sur une réponse inattendue : une purge muette ne prouve rien.
printf '%s\n' "$report" | jq -e '(.dry_run | type) == "boolean" and (.comptes | type) == "array"' >/dev/null \
  || { echo "purge: unexpected API response" >&2; exit 1; }
printf '%s\n' "$report" | jq -r '"purge DC-12 \(if .dry_run then "essai à blanc" else "appliquée" end) : \(.comptes | length) compte(s)"'
