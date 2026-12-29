#!/usr/bin/env bash
# Recipe `resume`: restart the container and re-emit the result (the published port can change).
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"
name="$(container_from_payload)"
[ -n "$name" ] || die "no container for this workspace"
docker start "$name" >&2
port="$(wait_ready "$name")"
record_host_key "$name" "$port"
ssh_check "$port"
emit_result "$name" "$port"
