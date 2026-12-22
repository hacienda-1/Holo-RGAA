#!/usr/bin/env bash
# Auto-test de scripts/diag-disque-basemind.sh avec df et basemind simulés : chaque cas donne le code attendu.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script="$here/../diag-disque-basemind.sh"
w=$(mktemp -d); trap 'chmod -R u+w "$w"; rm -rf "$w"' EXIT
mkdir -p "$w/bin" "$w/home" "$w/tmp"
fail=0
# df simulé : pourcentage et espace libre pilotés par STUB_PCT / STUB_AVAIL_K.
cat >"$w/bin/df" <<'S'
#!/usr/bin/env bash
printf 'Filesystem 1K-blocks Used Available Capacity Mounted\n/dev/x 400000000 1 %s %s%% /\n' "${STUB_AVAIL_K:-100000000}" "${STUB_PCT:-50}"
S
# basemind simulé : stats / status / doctor lisent des JSON fournis par l'environnement.
cat >"$w/bin/basemind" <<'S'
#!/usr/bin/env bash
case $1 in
  cache) echo "${STUB_STATS:-{\}}" ;;
  status) echo "${STUB_STATUS:-{\"file_count\":10}}" ;;
  doctor) echo "${STUB_DOCTOR:-{\"ok\":true\}}" ;;
esac
S
chmod +x "$w/bin/df" "$w/bin/basemind"

run() { # nom code_attendu [args...] ; variables STUB_* héritées de l'environnement
  local name=$1 want=$2; shift 2
  local got=0
  env HOME="$w/home" TMPDIR="$w/tmp" PATH="$w/bin:$PATH" DIAG_TARGET_ROOT="$w/absent" "$script" "$@" >"$w/out" 2>&1 || got=$?
  [[ $got -eq $want ]] || { echo "FAIL: $name (exit $got, want $want)"; sed 's/^/    /' "$w/out"; fail=1; }
}

run "volume sain"                0
STUB_PCT=85 run "alerte à 85 %"  1
STUB_PCT=95 run "critique à 95 %" 2
STUB_AVAIL_K=1000 run "critique faute d'espace libre" 2
STUB_PCT=85 run "seuil réglable" 0 --warn 90
STUB_STATS='{"last_gc":{"status":"starved","consecutive_degraded_cycles":2,"detail":"d"}}' run "GC dégradée" 1
STUB_STATS='{"last_gc":{"status":"ok","consecutive_degraded_cycles":0}}' run "GC saine" 0
run "check-index sans --root"    3 --check-index
run "check-index ok"             0 --root "$w/tmp" --check-index
STUB_STATUS='{"file_count":0}' run "index vide" 4 --root "$w/tmp" --check-index
STUB_STATUS='{"file_count":5,"notice":{"state":"building_index"}}' run "indexation en cours" 4 --root "$w/tmp" --check-index
STUB_STATUS='{"file_count":5,"indexing":true}' run "indexing=true" 4 --root "$w/tmp" --check-index
STUB_DOCTOR='{"ok":false}' run "doctor en échec" 4 --root "$w/tmp" --check-index
run "option inconnue"            3 --nope
if [[ $(id -u) -ne 0 ]]; then # root ignore les droits : la sonde ne peut pas échouer
  chmod 555 "$w/tmp"; run "écriture temporaire impossible" 3; chmod 755 "$w/tmp"
fi
exit $fail
