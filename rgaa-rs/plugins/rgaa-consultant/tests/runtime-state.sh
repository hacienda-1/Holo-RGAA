#!/usr/bin/env bash
set -euo pipefail

hook="$(cd "$(dirname "$0")/.." && pwd)/scripts/check-runtime.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

project="$tmp/project"
mkdir "$project" "$tmp/bin"
printf '{"dependencies":{"react":"*"}}\n' > "$project/package.json"
git -C "$project" init -q
mkdir -p "$project/src"
touch "$project/src/My file.jsx"
# Keep the marker name stable so we can exercise an existing destination.
printf '#!/usr/bin/env bash\nprintf "12345\\n"\n' > "$tmp/bin/date"
chmod +x "$tmp/bin/date"
export PATH="$tmp/bin:$PATH"

session() {
  jq -cn --arg cwd "$project" '{hook_event_name:"SessionStart", $cwd}' |
    env -u CLAUDE_PROJECT_DIR "$hook"
}

edit() {
  jq -cn --arg cwd "$project" --arg file "$project/src/My file.jsx" \
    '{hook_event_name:"PostToolUse", tool_name:"Edit", tool_input:{file_path:$file}, $cwd}' |
    env -u CLAUDE_PROJECT_DIR "$hook"
}

expect_rejected() {
  if "$@" 2>"$tmp/error"; then
    echo "Expected $1 to reject the runtime state path" >&2
    exit 1
  fi
  grep -Eq 'Could not write runtime state|Refusing symlink path' "$tmp/error"
}

session
session
[[ $(cat "$project/.rgaa/env") == $'RGAA_FRAMEWORK=react\nRGAA_FRAMEWORK=react' ]]
edit
marker="$project/.rgaa/state/stale_My_file_jsx_12345"
[[ -f "$marker" && ! -s "$marker" ]]
edit

# Verify rejection of dangling links without pointing any fixture outside the project.
rm "$marker"
ln -s missing "$marker"
expect_rejected edit
[[ ! -e "$project/.rgaa/state/missing" ]]

rm -r "$project/.rgaa/state"
ln -s missing "$project/.rgaa/state"
expect_rejected edit

rm "$project/.rgaa/env"
ln -s missing "$project/.rgaa/env"
expect_rejected session
[[ ! -e "$project/.rgaa/missing" ]]

rm -r "$project/.rgaa"
ln -s missing "$project/.rgaa"
expect_rejected session
expect_rejected edit
[[ ! -e "$project/missing" ]]

echo "Runtime state hook checks passed"
