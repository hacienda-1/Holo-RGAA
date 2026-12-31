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

# L'en-tête passe par l'entrée standard : la clé n'apparaît pas dans les arguments de curl (ps).
if [ "$apply" = true ]; then dry_run=false; else dry_run=true; fi
report=$(printf 'Authorization: Bearer %s\n' "$RGAA_ADMIN_API_KEY" | curl --fail --silent --show-error --max-time 120 -X POST \
  -H @- -H 'Content-Type: application/json' \
  -d "{\"dry_run\": $dry_run}" \
  "$api_url/v1/admin/comptes/purge")

# Refuse de conclure sur une réponse inattendue : une purge muette ne prouve rien.
# Le mode du rapport doit être celui demandé : un essai à blanc ne prouve pas une suppression.
printf '%s\n' "$report" | jq -e --argjson mode "$dry_run" '.dry_run == $mode and (.comptes | type) == "array"' >/dev/null \
  || { echo "purge: unexpected API response" >&2; exit 1; }
printf '%s\n' "$report" | jq -r '"purge DC-12 \(if .dry_run then "essai à blanc" else "appliquée" end) : \(.comptes | length) compte(s)"'
