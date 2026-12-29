#!/usr/bin/env bash
# Recipe `suspend`: stop the container; its disk and host keys survive.
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"
name="$(container_from_payload)"
[ -n "$name" ] || die "no container for this workspace"
docker stop "$name" >&2
