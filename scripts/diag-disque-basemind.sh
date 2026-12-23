#!/usr/bin/env bash
# Diagnostic NON DESTRUCTIF : occupation disque, caches Cargo/Basemind, état de la GC Basemind.
# Voir docs/exploitation-disque-basemind.md. Ne supprime rien, ne lance ni GC réelle ni scan.
# Seule écriture : un petit fichier temporaire de sonde, créé puis retiré, dans les répertoires
# de cache listés ci-dessous (jamais dans un dépôt git, jamais dans le workspace source).
#
# Codes de sortie : 0 ok · 1 alerte (warn) · 2 critique · 3 écriture temporaire impossible ou
# usage invalide · 4 smoke check d'indexation en échec (--check-index).
set -uo pipefail

WARN_PCT=${DIAG_WARN_PCT:-80}
CRIT_PCT=${DIAG_CRIT_PCT:-90}
MIN_FREE_GIB=${DIAG_MIN_FREE_GIB:-10}
DU_TIMEOUT=${DIAG_DU_TIMEOUT:-60}
TARGET_ROOT=${DIAG_TARGET_ROOT:-/srv/pierre/.cache/w-target}
ROOT=""
CHECK_INDEX=0

usage() {
  cat <<'EOF'
Usage : diag-disque-basemind.sh [--warn PCT] [--crit PCT] [--min-free-gib N]
                                [--target-root DIR] [--root DIR] [--check-index]
  --warn / --crit     seuils d'occupation du volume en % (défaut 80 / 90)
  --min-free-gib      espace libre minimal avant alerte critique (défaut 10)
  --target-root       dossier des CARGO_TARGET_DIR par worktree (défaut /srv/pierre/.cache/w-target)
  --root DIR          workspace à inspecter (sinon aucun workspace n'est visé)
  --check-index       avec --root : smoke check d'indexation (indexing=false) après reconstruction
EOF
}

need() { [[ $# -ge 2 && -n ${2:-} ]] || { echo "ERREUR : $1 attend une valeur" >&2; usage >&2; exit 3; }; }

while [[ $# -gt 0 ]]; do
  case $1 in
    --warn) need "$@"; WARN_PCT=$2; shift 2 ;;
    --crit) need "$@"; CRIT_PCT=$2; shift 2 ;;
    --min-free-gib) need "$@"; MIN_FREE_GIB=$2; shift 2 ;;
    --target-root) need "$@"; TARGET_ROOT=$2; shift 2 ;;
    --root) need "$@"; ROOT=$2; shift 2 ;;
    --check-index) CHECK_INDEX=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "option inconnue : $1" >&2; usage >&2; exit 3 ;;
  esac
done
if [[ $CHECK_INDEX -eq 1 && -z $ROOT ]]; then
  echo "ERREUR : --check-index exige --root explicite (aucun workspace n'est visé par défaut)" >&2; exit 3
fi
[[ $WARN_PCT =~ ^[0-9]+$ && $CRIT_PCT =~ ^[0-9]+$ && $MIN_FREE_GIB =~ ^[0-9]+$ ]] \
  || { echo "ERREUR : seuils numériques entiers attendus" >&2; exit 3; }

DATA_HOME=${BASEMIND_DATA_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/basemind}
CARGO_HOME_DIR=${CARGO_HOME:-$HOME/.cargo}
SCCACHE_HOME=${SCCACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/sccache}
TMP_DIR=${TMPDIR:-/tmp}

level=0 # 0 ok, 1 warn, 2 crit
err_file=/dev/null
raise() { (( $1 > level )) && level=$1; return 0; }
say() { printf '%s\n' "$*"; }

# --- 1. Sonde d'écriture temporaire : échoue explicitement, sans rien masquer -------------------
say "== Écriture temporaire =="
probe_failed=0
for d in "$TMP_DIR" "$DATA_HOME" "$TARGET_ROOT"; do
  [[ -d $d ]] || { say "  SKIP  $d (absent)"; continue; }
  if ! command -v git >/dev/null 2>&1; then
    say "  REFUS $d : git indisponible, statut « dépôt git » invérifiable — sonde non écrite"
    continue
  fi
  if git -C "$d" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    say "  REFUS $d est dans un dépôt git : sonde non écrite (le workspace source n'est jamais ciblé)"
    continue
  fi
  if f=$(mktemp "$d/.diag-sonde.XXXXXX" 2>/dev/null) \
     && head -c 1048576 /dev/zero >"$f" 2>/dev/null && sync "$f" 2>/dev/null; then
    rm -f -- "$f"; say "  OK    $d"
  else
    [[ -n ${f:-} ]] && rm -f -- "$f"
    say "  ÉCHEC $d : écriture temporaire impossible (disque plein, quota ou droits)"
    probe_failed=1
  fi
done
if [[ $probe_failed -eq 1 ]]; then
  say "CRITIQUE : écriture temporaire impossible. Ne lancez ni build, ni scan, ni GC avant d'avoir libéré de l'espace."
  exit 3
fi

# --- 2. Volumes -------------------------------------------------------------------------------
say; say "== Volumes (alerte ≥ ${WARN_PCT} %, critique ≥ ${CRIT_PCT} % ou < ${MIN_FREE_GIB} GiB libres) =="
declare -A seen
for p in / "$TMP_DIR" "$DATA_HOME" "$CARGO_HOME_DIR" "$SCCACHE_HOME" "$TARGET_ROOT"; do
  [[ -e $p ]] || continue
  read -r mnt size_k used_k avail_k pct < <(timeout "$DU_TIMEOUT" df -Pk "$p" 2>/dev/null | awk 'NR==2 {gsub("%","",$5); print $6, $2, $3, $4, $5}')
  if [[ -z $mnt || -z $size_k || -z $used_k || -z $avail_k || -z $pct ]]; then
    say "  ÉCHEC df sur $p : informations indisponibles ou trop lentes (défaut signalé, pas une saturation)"
    raise 1; continue
  fi
  [[ -n ${seen[$mnt]:-} ]] && continue; seen[$mnt]=1
  free_gib=$(( avail_k / 1048576 ))
  if (( pct >= CRIT_PCT || free_gib < MIN_FREE_GIB )); then tag=CRITIQUE; raise 2
  elif (( pct >= WARN_PCT )); then tag=ALERTE; raise 1
  else tag=ok; fi
  say "  $tag  $mnt  ${pct} % utilisé, $(( used_k / 1048576 )) / $(( size_k / 1048576 )) GiB, ${free_gib} GiB libres"
done
say "  (le volume est partagé : l'occupation d'autres utilisateurs n'est pas lisible et n'apparaît que dans ce pourcentage)"

# --- 3. Inventaire des caches (taille, nature) -------------------------------------------------
size_of() { # chemin -> taille, ou "n/a" si du échoue ou dépasse le délai
  local k; k=$(timeout "$DU_TIMEOUT" du -sk -- "$1" 2>/dev/null | awk 'NR==1 {print $1}')
  if [[ -z $k ]]; then echo "n/a"; else echo "$(( k / 1024 )) MiB"; fi
}
row() { printf '  %-52s %12s  %s\n' "$1" "$(size_of "$1")" "$2"; }
say; say "== Caches (lecture seule ; du limité à ${DU_TIMEOUT}s par chemin) =="
say " Cargo / compilation"
[[ -d $CARGO_HOME_DIR/registry ]] && row "$CARGO_HOME_DIR/registry" "UTILE aux builds (sinon retéléchargement)"
[[ -d $CARGO_HOME_DIR/git ]] && row "$CARGO_HOME_DIR/git" "UTILE aux builds (dépendances git)"
[[ -d $SCCACHE_HOME ]] && row "$SCCACHE_HOME" "UTILE aux builds (supprimable, builds suivants plus lents)"
if [[ -d $TARGET_ROOT ]]; then
  for t in "$TARGET_ROOT"/*/; do [[ -d $t ]] && row "${t%/}" "SUPPRIMABLE une fois la tâche finie (un par worktree)"; done
fi
if [[ -n ${CARGO_TARGET_DIR:-} && -d ${CARGO_TARGET_DIR} && $CARGO_TARGET_DIR != "$TARGET_ROOT"/* ]]; then
  row "$CARGO_TARGET_DIR" "SUPPRIMABLE (CARGO_TARGET_DIR courant)"
fi
if [[ -n $ROOT ]]; then
  for t in "$ROOT/target" "$ROOT/rgaa-rs/target"; do [[ -d $t ]] && row "$t" "SUPPRIMABLE (target dans le workspace : signalé, jamais touché)"; done
fi
say " Basemind ($DATA_HOME)"
for sub in cache/workspaces cache/blobs cache/groups grammars registry; do
  [[ -d $DATA_HOME/$sub ]] && row "$DATA_HOME/$sub" "RECONSTRUCTIBLE (index dérivé ; GC ou reconstruction)"
done
[[ -d $DATA_HOME/cache/repos ]] && row "$DATA_HOME/cache/repos" "NE PAS SUPPRIMER (notes mémoire, non reconstruites)"
[[ -d $DATA_HOME/agents ]] && row "$DATA_HOME/agents" "NE PAS SUPPRIMER (audit et verrous des agents)"

# --- 4. GC Basemind observable (stats en lecture seule) ----------------------------------------
say; say "== GC Basemind =="
if ! command -v basemind >/dev/null 2>&1; then
  say "  basemind absent du PATH : section ignorée"
else
  stats_root=${ROOT:-$TMP_DIR} # sans --root, un répertoire neutre : le workspace source n'est jamais ouvert
  err_file=$(mktemp "${TMP_DIR}/.diag-stderr.XXXXXX" 2>/dev/null) || err_file=/dev/null
  trap '[[ $err_file == /dev/null ]] || rm -f -- "$err_file"' EXIT
  : >"$err_file"
  if stats=$(basemind cache stats --json --root "$stats_root" 2>"$err_file"); then
    summary=$(python3 -I -c '
import json, sys
d = json.load(sys.stdin); g = d.get("last_gc") or {}
n = int(g.get("consecutive_degraded_cycles") or 0)
print(n)
print("  total_bytes=%s orphan_blobs=%s/%s" % (d.get("total_bytes"), d.get("orphan_blob_count"), d.get("blob_count")))
if d.get("budget_warning"): print("  budget_warning=%s" % d["budget_warning"])
print("  last_gc: status=%s degraded_cycles=%s removed=%s freed=%s" % (g.get("status", "jamais exécutée"), n, g.get("removed"), g.get("bytes_freed")))
if g.get("detail"): print("  détail : %s" % g["detail"])
' <<<"$stats" 2>"$err_file") || summary=""
    if [[ -z $summary ]]; then
      say "  ÉCHEC lecture de la sortie de 'basemind cache stats --json' (stderr ou JSON invalide ?) :"
      [[ -s $err_file ]] && sed 's/^/    /' "$err_file"
      sed 's/^/    /' <<<"$stats"
      raise 1
    else
      degraded=$(head -n1 <<<"$summary"); tail -n +2 <<<"$summary"
      if (( degraded > 0 )); then say "  ALERTE : la GC est dégradée (cycles consécutifs : $degraded). État non masqué : voir docs/exploitation-disque-basemind.md"; raise 1; fi
    fi
  else
    say "  ÉCHEC 'basemind cache stats' : $stats"
    [[ -s $err_file ]] && sed 's/^/    /' "$err_file"
    raise 1
  fi
fi

# --- 5. Smoke check d'indexation (après reconstruction) ----------------------------------------
index_fail=0
if [[ $CHECK_INDEX -eq 1 ]]; then
  say; say "== Smoke check d'indexation ($ROOT) =="
  command -v basemind >/dev/null 2>&1 || { say "  ÉCHEC basemind absent du PATH"; exit 4; }
  err_file=$(mktemp "${TMP_DIR}/.diag-stderr.XXXXXX" 2>/dev/null) || err_file=/dev/null
  trap '[[ $err_file == /dev/null ]] || rm -f -- "$err_file"' EXIT
  : >"$err_file"
  if out=$(basemind status --json --root "$ROOT" 2>"$err_file") && msg=$(python3 -I -c '
import json, sys
d = json.load(sys.stdin)
bad = []
if not d.get("file_count"): bad.append("file_count=%s (index vide)" % d.get("file_count"))
if d.get("indexing") not in (None, False): bad.append("indexing=%s" % d.get("indexing"))
if d.get("notice"): bad.append("notice=%s" % json.dumps(d["notice"]))
print("; ".join(bad) if bad else "indexing=false file_count=%s" % d["file_count"])
sys.exit(1 if bad else 0)
' <<<"$out" 2>"$err_file"); then
    say "  OK    $msg"
  else
    say "  ÉCHEC ${msg:-$out}"
    [[ -s $err_file ]] && sed 's/^/    /' "$err_file"
    index_fail=1
  fi
  : >"$err_file"
  if dr=$(basemind doctor --json --root "$ROOT" 2>"$err_file") && python3 -I -c 'import json,sys; sys.exit(0 if json.load(sys.stdin).get("ok") is True else 1)' <<<"$dr" 2>/dev/null; then
    say "  OK    basemind doctor"
  else
    say "  ÉCHEC basemind doctor (lancez 'basemind doctor --root $ROOT' pour le détail)"; index_fail=1
  fi
fi

say
case $level in 0) say "RÉSULTAT : ok" ;; 1) say "RÉSULTAT : ALERTE" ;; 2) say "RÉSULTAT : CRITIQUE" ;; esac
(( index_fail )) && exit 4
exit $level
