#!/usr/bin/env bash
# Run by hand, in two steps, to bake the Claude sign-in into the image workspaces boot from:
#   docker-auth.sh start    then sign in:  docker exec -it holo-rgaa-orca-auth claude auth login
#   docker-auth.sh commit   verifies the sign-in, commits holo-rgaa-orca:auth, removes the container
set -euo pipefail
. "$(dirname "$0")/docker-common.sh"

case "${1:-}" in
  start)
    docker image inspect "$image_base" >/dev/null 2>&1 || die "run docker-base-image.sh first"
    docker rm -f "$auth_container" >/dev/null 2>&1 || true
    docker run -d --name "$auth_container" --entrypoint sleep "$image_base" infinity >&2
    echo "Now run: docker exec -it $auth_container claude auth login   (then: $0 commit)" >&2
    ;;
  commit)
    docker exec "$auth_container" claude auth status --text >&2 \
      || die "claude is not signed in inside $auth_container; refusing to commit"
    # sshd never ran here, but never let a host key into a shared image.
    docker exec "$auth_container" sh -c 'rm -f /etc/ssh/ssh_host_*'
    docker commit --change 'ENTRYPOINT ["/usr/local/bin/orca-docker-ssh-entrypoint"]' --change 'CMD []' \
      "$auth_container" "$image_auth" >&2
    docker rm -f "$auth_container" >&2
    docker image inspect "$image_auth" --format 'entrypoint: {{json .Config.Entrypoint}}' >&2
    ;;
  *) die "usage: $0 start|commit" ;;
esac
