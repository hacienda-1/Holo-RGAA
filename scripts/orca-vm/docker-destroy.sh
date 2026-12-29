#!/usr/bin/env bash
# Recipe `destroy`: remove the container, and its known_hosts entry if it still matches.
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"
name="$(container_from_payload)"
[ -n "$name" ] || die "no container for this workspace"
if [ "$(docker inspect -f '{{.State.Running}}' "$name" 2>/dev/null)" = true ]; then
  port="$(docker port "$name" 22/tcp | sed -n 's/^127\.0\.0\.1://p' | head -1)"
  pub="$(docker exec "$name" cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null || true)"
  if [ -n "$port" ] && [ -n "$pub" ] && grep -qxF "[127.0.0.1]:$port $pub" "$known_hosts" 2>/dev/null; then
    ssh-keygen -q -R "[127.0.0.1]:$port" -f "$known_hosts" >/dev/null 2>&1 || true
  fi
fi # a stopped container has no port; create replaces a stale entry for a reused port anyway
docker rm -f "$name" >&2
