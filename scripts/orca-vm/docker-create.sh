#!/usr/bin/env bash
# Recipe `create`: one container per workspace from the signed-in image, reached over SSH.
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"

: "${ORCA_VM_INSTANCE_ID:?ORCA_VM_INSTANCE_ID is not set}"
name="$(container_name "$ORCA_VM_INSTANCE_ID")"
repo_url="${ORCA_DOCKER_REPO_URL:-$(git remote get-url origin)}"
case "$repo_url" in https://*) ;; *) die "repo URL must be https (the token helper is https-only): $repo_url" ;; esac
GH_TOKEN="${GH_TOKEN:-${GITHUB_TOKEN:-$(gh auth token 2>/dev/null || true)}}"
[ -n "$GH_TOKEN" ] || die "no git token: set GH_TOKEN or run gh auth login"
export GH_TOKEN
docker image inspect "$image_auth" >/dev/null 2>&1 \
  || die "image $image_auth is missing: run scripts/orca-vm/docker-base-image.sh then docker-auth.sh"
ensure_key

created=
trap 'rc=$?; [ $rc -eq 0 ] || [ -z "$created" ] || docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
if docker container inspect "$name" >/dev/null 2>&1; then
  docker start "$name" >&2 # re-run for the same instance: reuse, don't duplicate
else
  created=1
  # `-e GH_TOKEN` (name only) passes the value from this env without putting it on the argv.
  docker run -d --name "$name" --label "orca.instance=$ORCA_VM_INSTANCE_ID" -p 127.0.0.1::22 \
    -e ORCA_SSH_PUBLIC_KEY="$(cat "$key.pub")" -e GH_TOKEN "$image_auth" >&2
fi

port="$(wait_ready "$name")"
[ -n "$port" ] || die "container $name has no published SSH port"
record_host_key "$name" "$port"
# Blobless, single-threaded clone: a full clone's index-pack got OOM-killed on this shared box.
docker exec "$name" sh -c 'export GIT_TERMINAL_PROMPT=0
  [ -d "$1/.git" ] || git -c pack.threads=1 clone -q --filter=blob:none "$2" "$1"' \
  sh "$project_root" "$repo_url" >&2
ssh_check "$port"
emit_result "$name" "$port"
