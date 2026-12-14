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

reject_symlink() {
  if [[ -L "$1" ]]; then
    log "Refusing symlink path: $1"
    exit 1
  fi
}

# These pathname checks cannot stop a same-user process swapping a component
# between the check and a later write.

# Environment values first: a hand invocation can still set them, and the
# payload parsing below overwrites the same names.
ENV_HOOK_EVENT="${HOOK_EVENT:-}"
ENV_TOOL_NAME="${TOOL_NAME:-}"
ENV_FILE_PATH="${TOOL_FILE_PATH:-}"
SELECTED_PROJECT_DIR="${CLAUDE_PROJECT_DIR:-}"

# Read the payload once: stdin is not seekable, so each field is pulled from
# the same buffered copy rather than re-reading it.
PAYLOAD=""
if [[ ! -t 0 ]]; then
  PAYLOAD="$(cat || true)"
fi

if [[ -n $PAYLOAD ]]; then
  command -v jq >/dev/null 2>&1 || {
    log "jq is required to read Claude Code hook payloads"
    exit 1
  }
  jq -e 'type == "object"' <<< "$PAYLOAD" >/dev/null 2>&1 || {
    log "invalid Claude Code hook payload"
    exit 1
  }
fi

# Pull one dotted path out of the payload, empty when absent or unparsable.
payload_field() {
  local path="$1"
  [[ -n $PAYLOAD ]] || return 0
  jq -r "$path // empty" <<< "$PAYLOAD" 2>/dev/null || true
}

HOOK_EVENT="$(payload_field '.hook_event_name')"
HOOK_EVENT="${HOOK_EVENT:-$ENV_HOOK_EVENT}"
TOOL_NAME="$(payload_field '.tool_name')"
TOOL_NAME="${TOOL_NAME:-$ENV_TOOL_NAME}"
FILE_PATH="$(payload_field '.tool_input.file_path')"
FILE_PATH="${FILE_PATH:-$ENV_FILE_PATH}"
PAYLOAD_CWD="$(payload_field '.cwd')"
HOOK_CWD="${PAYLOAD_CWD:-$PWD}"
if [[ "$HOOK_CWD" != /* ]]; then
  HOOK_CWD="$PWD/$HOOK_CWD"
fi
if [[ ! -d "$HOOK_CWD" ]]; then
  log "hook working directory is unavailable; skipping project state"
  exit 0
fi
IS_GIT_WORKTREE=1
PROJECT_ROOT="$(git -C "$HOOK_CWD" rev-parse --show-toplevel 2>/dev/null)" || {
  IS_GIT_WORKTREE=0
  PROJECT_ROOT="${CLAUDE_PROJECT_DIR:-$HOOK_CWD}"
  [[ -d "$PROJECT_ROOT" ]] || PROJECT_ROOT="$HOOK_CWD"
}
if [[ "$HOOK_EVENT" == "SessionStart" ]]; then
  PROJECT_ROOT="${SELECTED_PROJECT_DIR:-$HOOK_CWD}"
  [[ -d "$PROJECT_ROOT" ]] || PROJECT_ROOT="$HOOK_CWD"
fi
while [[ "$PROJECT_ROOT" != "/" && "$PROJECT_ROOT" == */ ]]; do
  PROJECT_ROOT="${PROJECT_ROOT%/}"
done
reject_symlink "$PROJECT_ROOT"
PROJECT_ROOT="$(cd -- "$PROJECT_ROOT" && pwd -P)"
CLAUDE_PROJECT_DIR="$PROJECT_ROOT"

canonical_file_path() {
  local file="$1" parent name
  [[ "$file" == /* ]] || file="$HOOK_CWD/$file"
  [[ -e "$file" ]] || return 1
  if [[ -L "$file" ]]; then
    log "Refusing symlink edit target: $file"
    return 1
  fi
  parent="${file%/*}"
  name="${file##*/}"
  [[ -n "$parent" ]] || parent="/"
  parent="$(cd -- "$parent" 2>/dev/null && pwd -P)" || return 1
  if [[ "$parent" == "/" ]]; then
    printf '/%s\n' "$name"
  else
    printf '%s/%s\n' "$parent" "$name"
  fi
}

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

# Mark audit state stale for files matching the edit
mark_stale() {
  local file="$1"
  local rgaa_dir="${CLAUDE_PROJECT_DIR}/.rgaa"
  local state_dir="${CLAUDE_PROJECT_DIR}/.rgaa/state"
  local marker="${state_dir}/stale_$(basename "$file" | sed 's/[^a-zA-Z0-9]/_/g')_$(date +%s)"
  reject_symlink "$CLAUDE_PROJECT_DIR"
  reject_symlink "$rgaa_dir"
  reject_symlink "$state_dir"
  reject_symlink "$marker"
  mkdir -p "$state_dir"
  # In a real implementation, this would update a finding-to-file mapping
  # For now, just touch a stale marker
  touch "$marker"
  log "Marked audit state stale for $file"
}

# On SessionStart, detect framework and config
if [[ "$HOOK_EVENT" == "SessionStart" ]]; then
  rgaa_dir="${CLAUDE_PROJECT_DIR}/.rgaa"
  reject_symlink "$CLAUDE_PROJECT_DIR"
  reject_symlink "$rgaa_dir"
  reject_symlink "${rgaa_dir}/env"
  reject_symlink "${rgaa_dir}/config.yaml"
  framework=$(detect_framework "$CLAUDE_PROJECT_DIR")
  log "Detected framework: $framework"
  # Export for downstream skills/agents. The directory is created first: the
  # append used to fail outright on a project with no .rgaa/ yet, which is
  # every project on its first session.
  mkdir -p "$rgaa_dir"
  echo "RGAA_FRAMEWORK=$framework" >> "${rgaa_dir}/env"
  if [[ -f "${rgaa_dir}/config.yaml" ]]; then
    log "Found .rgaa/config.yaml"
  else
    log "No .rgaa/config.yaml found; using defaults"
  fi
fi

# On PostToolUse Edit|Write, mark affected findings stale
if [[ "$HOOK_EVENT" == "PostToolUse" ]]; then
  if [[ "$TOOL_NAME" =~ ^(Edit|Write|MultiEdit)$ ]] && [[ -n "$FILE_PATH" ]]; then
    if [[ "$IS_GIT_WORKTREE" != 1 ]]; then
      log "not in a Git worktree; skipping stale marker"
      exit 0
    fi
    canonical_file="$(canonical_file_path "$FILE_PATH")" || {
      log "could not resolve edited file path; skipping stale marker"
      exit 0
    }
    case "$canonical_file" in
      "$PROJECT_ROOT"/*) mark_stale "$canonical_file" ;;
      *) log "edited file is outside the active Git worktree; skipping stale marker" ;;
    esac
  fi
fi

exit 0
