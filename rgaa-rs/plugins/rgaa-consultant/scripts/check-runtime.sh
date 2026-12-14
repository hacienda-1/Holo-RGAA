#!/usr/bin/env bash
# check-runtime.sh — Detect framework/config and mark findings stale after edits
#
# Claude Code hands a hook its payload as JSON on stdin (hook_event_name,
# tool_name, tool_input.file_path, cwd), not as HOOK_EVENT / TOOL_NAME
# environment variables. This script read those variables for both of its
# branches, so neither branch ever ran: every invocation fell through to
# `exit 0`. It now parses stdin, and keeps the environment variables as a
# fallback so it stays callable by hand.

set -euo pipefail

CLAUDE_PLUGIN_ROOT="${CLAUDE_PLUGIN_ROOT:-${0%/*}/..}"

log() {
  echo "[rgaa-runtime] $*" >&2
}

# Environment values first: a hand invocation can still set them, and the
# payload parsing below overwrites the same names.
ENV_HOOK_EVENT="${HOOK_EVENT:-}"
ENV_TOOL_NAME="${TOOL_NAME:-}"
ENV_FILE_PATH="${TOOL_FILE_PATH:-}"

# Read the payload once: stdin is not seekable, so each field is pulled from
# the same buffered copy rather than re-reading it.
PAYLOAD=""
if [[ ! -t 0 ]]; then
  PAYLOAD="$(cat || true)"
fi

# Pull one dotted path out of the payload, empty when absent or unparsable.
payload_field() {
  local path="$1"
  [[ -n $PAYLOAD ]] || return 0
  command -v jq >/dev/null 2>&1 || return 0
  jq -r "$path // empty" <<< "$PAYLOAD" 2>/dev/null || true
}

HOOK_EVENT="$(payload_field '.hook_event_name')"
HOOK_EVENT="${HOOK_EVENT:-$ENV_HOOK_EVENT}"
TOOL_NAME="$(payload_field '.tool_name')"
TOOL_NAME="${TOOL_NAME:-$ENV_TOOL_NAME}"
FILE_PATH="$(payload_field '.tool_input.file_path')"
FILE_PATH="${FILE_PATH:-$ENV_FILE_PATH}"
PAYLOAD_CWD="$(payload_field '.cwd')"
CLAUDE_PROJECT_DIR="${CLAUDE_PROJECT_DIR:-${PAYLOAD_CWD:-.}}"

# Detect framework from project structure
detect_framework() {
  local project_dir="$1"
  if [[ -f "$project_dir/package.json" ]]; then
    if grep -q '"next"' "$project_dir/package.json"; then
      echo "next"
      return
    fi
    if grep -q '"react"' "$project_dir/package.json"; then
      echo "react"
      return
    fi
    if grep -q '"vue"' "$project_dir/package.json"; then
      echo "vue"
      return
    fi
    if grep -q '"@angular/core"' "$project_dir/package.json"; then
      echo "angular"
      return
    fi
  fi
  echo "unknown"
}

# Anchor writes to the selected project. Open each child relative to its
# parent descriptor so a path check cannot be raced by a symlink swap.
write_runtime_state() {
  if ! command -v python3 >/dev/null 2>&1; then
    log "Python 3 is required for safe runtime state writes"
    return 1
  fi
  python3 -I - "$CLAUDE_PROJECT_DIR" "$@" <<'PY'
import os
import stat
import sys
from contextlib import ExitStack


def open_directory(name, parent):
    try:
        os.mkdir(name, dir_fd=parent)
    except FileExistsError:
        pass
    return os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)


project, operation, value = sys.argv[1:]
try:
    with ExitStack() as handles:
        root = os.open(project, os.O_RDONLY | os.O_DIRECTORY)
        handles.callback(os.close, root)
        directory = open_directory(".rgaa", root)
        handles.callback(os.close, directory)
        if operation == "env":
            name = "env"
            flags = os.O_APPEND
        else:
            directory = open_directory("state", directory)
            handles.callback(os.close, directory)
            name = value
            flags = 0

        fd = os.open(name, flags | os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK,
                     0o666, dir_fd=directory)
        handles.callback(os.close, fd)
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise OSError("runtime state destination must be a regular file with one link")
        if operation == "env":
            with os.fdopen(fd, "ab", closefd=False) as env:
                env.write(f"RGAA_FRAMEWORK={value}\n".encode("ascii"))
        else:
            os.utime(fd, None)
except (OSError, AttributeError, NotImplementedError) as error:
    sys.exit(f"[rgaa-runtime] Could not write runtime state: {error}")
PY
}

# Mark audit state stale for files matching the edit
mark_stale() {
  local file="$1" marker
  marker="stale_$(basename -- "$file" | sed 's/[^a-zA-Z0-9]/_/g')_$(date +%s)"
  write_runtime_state marker "$marker"
  log "Marked audit state stale for $file"
}

# On SessionStart, detect framework and config
if [[ "$HOOK_EVENT" == "SessionStart" ]]; then
  framework=$(detect_framework "$CLAUDE_PROJECT_DIR")
  log "Detected framework: $framework"
  # Export for downstream skills/agents, including on the first session.
  write_runtime_state env "$framework"
  if [[ -f "${CLAUDE_PROJECT_DIR}/.rgaa/config.yaml" ]]; then
    log "Found .rgaa/config.yaml"
  else
    log "No .rgaa/config.yaml found; using defaults"
  fi
fi

# On PostToolUse Edit|Write, mark affected findings stale
if [[ "$HOOK_EVENT" == "PostToolUse" ]]; then
  if [[ "$TOOL_NAME" =~ ^(Edit|Write|MultiEdit)$ ]] && [[ -n "$FILE_PATH" ]]; then
    mark_stale "$FILE_PATH"
  fi
fi

exit 0
