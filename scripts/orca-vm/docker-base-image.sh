#!/usr/bin/env bash
# Run by hand: builds the base image (tools, no agent sign-in). Then run docker-auth.sh.
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"
docker build -t "$image_base" "$(dirname "$0")" >&2
