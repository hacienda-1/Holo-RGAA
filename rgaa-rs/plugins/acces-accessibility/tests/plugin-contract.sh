#!/usr/bin/env bash
# plugin-contract.sh — Validate the acces-accessibility plugin's structure.
#
# Cheap, no network, no build. Run from anywhere:
#   ./rgaa-rs/plugins/acces-accessibility/tests/plugin-contract.sh

set -uo pipefail

# Without jq every check below fails with a misleading message, blaming the
# JSON rather than the missing tool.
command -v jq >/dev/null || { echo "❌ jq is required by this script"; exit 1; }

PLUGIN_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO_ROOT="$(cd "$PLUGIN_ROOT/../../.." && pwd)"
PLUGIN_NAME="acces-accessibility"
FAILURES=0

fail() { echo "❌ $1"; FAILURES=$((FAILURES + 1)); }
ok()   { echo "✅ $1"; }

need_file() {
  [[ -f "$PLUGIN_ROOT/$1" ]] && ok "exists: $1" || fail "missing: $1"
}

need_json() {
  if jq empty "$PLUGIN_ROOT/$1" 2>/dev/null; then ok "valid JSON: $1"
  else fail "invalid JSON: $1"; fi
}

echo "— files"
need_file ".claude-plugin/plugin.json"
need_file "README.md"

echo "— JSON"
need_json ".claude-plugin/plugin.json"

echo "— manifest"
MANIFEST="$PLUGIN_ROOT/.claude-plugin/plugin.json"
for field in name version description license; do
  v=$(jq -r ".$field // empty" "$MANIFEST" 2>/dev/null)
  [[ -n "$v" ]] && ok "manifest.$field = $v" || fail "manifest.$field is missing or empty"
done
name=$(jq -r '.name // empty' "$MANIFEST" 2>/dev/null)
[[ "$name" == "$PLUGIN_NAME" ]] \
  && ok "manifest.name matches the directory name" \
  || fail "manifest.name ($name) must equal the directory name ($PLUGIN_NAME)"

echo "— MCP server"
MKT="$REPO_ROOT/.claude-plugin/marketplace.json"
# Le moteur n'est plus au catalogue (#996) : on lit ses sources par chemin.
engine_root="$REPO_ROOT/rgaa-rs/plugins/rgaa-consultant"
engine_name=$(jq -r '.name // empty' "$engine_root/.claude-plugin/plugin.json" 2>/dev/null)
if [[ -e "$PLUGIN_ROOT/.mcp.json" ]]; then
  fail "must not declare a second rgaa-mcp server in .mcp.json"
else
  ok "does not declare a duplicate rgaa-mcp server"
fi
if [[ -n "$engine_name" ]] && jq -e --arg name "$engine_name" \
  '(.dependencies // []) | any(if type == "string" then . == $name else .name == $name end)' \
  "$MANIFEST" >/dev/null 2>&1; then
  ok "depends on the engine plugin $engine_name"
else
  fail "must depend on the engine plugin $engine_name"
fi

echo "— skills"
shopt -s nullglob
skill_dirs=("$PLUGIN_ROOT"/skills/*/)
if [[ ${#skill_dirs[@]} -eq 0 ]]; then
  fail "no skills found under skills/"
fi
for dir in "${skill_dirs[@]}"; do
  slug=$(basename "$dir")
  md="$dir/SKILL.md"
  if [[ ! -f "$md" ]]; then
    fail "skills/$slug has no SKILL.md"
    continue
  fi
  # Front matter must be the first line and must close.
  if [[ "$(head -1 "$md")" != "---" ]]; then
    fail "skills/$slug/SKILL.md does not open with front matter"
    continue
  fi
  # The front matter must actually close. Without a second `---`, the sed range
  # below runs to end of file and still finds `name` and `description`, so a
  # malformed skill would pass this check.
  if [[ "$(tail -n +2 "$md" | grep -c '^---$')" -eq 0 ]]; then
    fail "skills/$slug/SKILL.md front matter is never closed by a second ---"
    continue
  fi
  fm=$(sed -n '2,/^---$/p' "$md" | sed '$d')
  fm_name=$(printf '%s\n' "$fm" | sed -n 's/^name:[[:space:]]*//p' | head -1)
  fm_desc=$(printf '%s\n' "$fm" | sed -n 's/^description:[[:space:]]*//p' | head -1)
  [[ -n "$fm_desc" ]] && ok "skills/$slug has a description" \
                      || fail "skills/$slug/SKILL.md has no description"
  [[ "$fm_name" == "$slug" ]] && ok "skills/$slug name matches its directory" \
    || fail "skills/$slug/SKILL.md declares name '$fm_name', expected '$slug'"
done

echo "— marketplace"
# Décision du 19/12 (#996) : plugin hérité, sources conservées, hors catalogue d'installation.
if [[ -f "$MKT" ]]; then
  if jq -e --arg n "$PLUGIN_NAME" '.plugins[] | select(.name==$n)' "$MKT" >/dev/null 2>&1; then
    fail "marketplace.json ne doit plus proposer $PLUGIN_NAME"
  else
    ok "plugin hérité absent du catalogue d'installation"
  fi
else
  fail "no marketplace.json at the repository root"
fi

echo
if [[ $FAILURES -eq 0 ]]; then
  echo "contract OK"
else
  echo "$FAILURES failure(s)"
fi
exit $(( FAILURES > 0 ? 1 : 0 ))
