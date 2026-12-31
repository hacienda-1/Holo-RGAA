#!/bin/sh
# Test de la purge DC-12 planifiée (#574) : curl simulé, sans API ni base.
set -eu

root=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd)
script=$root/deploy/purge-comptes-agence.sh
tmp=$(mktemp -d "${TMPDIR:-/tmp}/purge-comptes-test.XXXXXX")
trap 'rm -rf "$tmp"' 0
trap 'rm -rf "$tmp"; exit 1' HUP INT TERM
mkdir "$tmp/bin"
# Le simulé journalise les arguments, l'entrée standard (en-tête) et répond avec reply.json.
cat > "$tmp/bin/curl" <<'SHIM'
#!/bin/sh
printf '%s\n' "$*" >> "$TMPDIR_TEST/curl.log"
cat > "$TMPDIR_TEST/curl.stdin"
cat "$TMPDIR_TEST/reply.json"
SHIM
chmod +x "$tmp/bin/curl"
TMPDIR_TEST=$tmp
export TMPDIR_TEST
reply() { printf '%s\n' "$1" > "$tmp/reply.json"; }
key_name=RGAA_ADMIN_API_KEY
run() { env PATH="$tmp/bin:$PATH" API_PORT=3042 "$key_name=cle-de-test" "$@"; }

# Par défaut : essai à blanc, sur le port local de l'instance ; la clé reste hors des arguments.
reply '{"dry_run":true,"comptes":[{"id":"a"},{"id":"b"}]}'
run "$script" > "$tmp/out"
grep -F -- '-d {"dry_run": true}' "$tmp/curl.log" >/dev/null
grep -F 'http://127.0.0.1:3042/v1/admin/comptes/purge' "$tmp/curl.log" >/dev/null
grep -F '2 compte(s)' "$tmp/out" >/dev/null
if grep -F cle-de-test "$tmp/curl.log" >/dev/null; then echo "clé dans les arguments de curl" >&2; exit 1; fi
grep -F 'Authorization: Bearer cle-de-test' "$tmp/curl.stdin" >/dev/null

# --apply : suppression réelle demandée.
reply '{"dry_run":false,"comptes":[]}'
run "$script" --apply > "$tmp/out"
grep -F -- '-d {"dry_run": false}' "$tmp/curl.log" >/dev/null
grep -F 'appliquée : 0 compte(s)' "$tmp/out" >/dev/null

# Refus : clé absente, argument inconnu, réponse inattendue, mode de la réponse différent du mode demandé.
if env PATH="$tmp/bin:$PATH" API_PORT=3042 "$script" >/dev/null 2>&1; then echo "clé absente acceptée" >&2; exit 1; fi
if run "$script" --force >/dev/null 2>&1; then echo "argument inconnu accepté" >&2; exit 1; fi
reply '{"ok":true}'
if run "$script" >/dev/null 2>&1; then echo "réponse inattendue acceptée" >&2; exit 1; fi
reply '{"dry_run":true,"comptes":[]}'
if run "$script" --apply >/dev/null 2>&1; then echo "--apply a accepté un rapport d'essai à blanc" >&2; exit 1; fi
echo "OK: purge DC-12 : essai à blanc par défaut, --apply explicite, clé hors arguments, réponses invalides refusées"
