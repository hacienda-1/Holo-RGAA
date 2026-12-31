#!/bin/sh
# Test de la purge DC-12 planifiée (#574) : curl simulé, sans API ni base.
set -eu

root=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd)
script=$root/deploy/purge-comptes-agence.sh
tmp=$(mktemp -d "${TMPDIR:-/tmp}/purge-comptes-test.XXXXXX")
trap 'rm -rf "$tmp"' 0
trap 'rm -rf "$tmp"; exit 1' HUP INT TERM
mkdir "$tmp/bin"
cat > "$tmp/bin/curl" <<'SHIM'
#!/bin/sh
printf '%s\n' "$*" >> "$CURL_LOG"
printf '%s\n' "$CURL_REPLY"
SHIM
chmod +x "$tmp/bin/curl"
CURL_LOG=$tmp/curl.log
CURL_REPLY='{"dry_run":true,"comptes":[{"id":"a"},{"id":"b"}]}'
export CURL_LOG CURL_REPLY
key_name=RGAA_ADMIN_API_KEY
run() { env PATH="$tmp/bin:$PATH" API_PORT=3042 "$key_name=cle-de-test" "$@"; }

# Par défaut : essai à blanc, sur le port local de l'instance.
run "$script" > "$tmp/out"
grep -F -- '-d {"dry_run": true}' "$CURL_LOG" >/dev/null
grep -F 'http://127.0.0.1:3042/v1/admin/comptes/purge' "$CURL_LOG" >/dev/null
grep -F '2 compte(s)' "$tmp/out" >/dev/null

# --apply : suppression réelle demandée.
run env CURL_REPLY='{"dry_run":false,"comptes":[]}' "$script" --apply > "$tmp/out"
grep -F -- '-d {"dry_run": false}' "$CURL_LOG" >/dev/null
grep -F 'appliquée : 0 compte(s)' "$tmp/out" >/dev/null

# Refus : clé absente, argument inconnu, réponse inattendue.
if env PATH="$tmp/bin:$PATH" API_PORT=3042 "$script" >/dev/null 2>&1; then echo "clé absente acceptée" >&2; exit 1; fi
if run "$script" --force >/dev/null 2>&1; then echo "argument inconnu accepté" >&2; exit 1; fi
if run env CURL_REPLY='{"ok":true}' "$script" >/dev/null 2>&1; then echo "réponse inattendue acceptée" >&2; exit 1; fi
echo "OK: purge DC-12 : essai à blanc par défaut, --apply explicite, réponses invalides refusées"
