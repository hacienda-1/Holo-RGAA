#!/bin/sh
# PID 1 of every workspace container: per-container host keys, the caller's key, then sshd.
set -eu
[ -n "${ORCA_SSH_PUBLIC_KEY:-}" ] || { echo "ORCA_SSH_PUBLIC_KEY is not set" >&2; exit 1; }
ssh-keygen -A # creates only missing keys, so a restarted container keeps its identity
install -d -m 700 /root/.ssh
printf '%s\n' "$ORCA_SSH_PUBLIC_KEY" >/root/.ssh/authorized_keys
chmod 600 /root/.ssh/authorized_keys
mkdir -p /run/sshd
# Not exec: sshd rewrites its process title over /proc/<pid>/environ, so this shell stays PID 1
# and keeps GH_TOKEN readable for git-credential-orca-env.
/usr/sbin/sshd -D -e &
sshd_pid=$!
trap 'kill -TERM "$sshd_pid"' TERM INT
wait "$sshd_pid" || wait "$sshd_pid"
