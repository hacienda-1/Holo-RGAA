#!/bin/sh
# PID 1 of every workspace container: per-container host keys, the caller's key, then sshd.
set -eu
[ -n "${ORCA_SSH_PUBLIC_KEY:-}" ] || { echo "ORCA_SSH_PUBLIC_KEY is not set" >&2; exit 1; }
ssh-keygen -A # creates only missing keys, so a restarted container keeps its identity
install -d -m 700 /root/.ssh
printf '%s\n' "$ORCA_SSH_PUBLIC_KEY" >/root/.ssh/authorized_keys
chmod 600 /root/.ssh/authorized_keys
mkdir -p /run/sshd
# exec keeps this environment (GH_TOKEN) on PID 1, where git-credential-orca-env reads it.
exec /usr/sbin/sshd -D -e
