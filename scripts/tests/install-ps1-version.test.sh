#!/usr/bin/env bash
# install.ps1 version resolution (issue #792): with no version given it pins the
# latest stable release and never falls back to master. Runs on Linux pwsh with
# the network cmdlets stubbed; the stubbed download fails, which stops the
# installer right after it announces the version it would install.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
ps1="$repo/rgaa-rs/install.ps1"
pwsh_bin="${PWSH:-pwsh}"
home="$(mktemp -d)"
trap 'rm -rf "$home"' EXIT

# $1: body of the stubbed Invoke-RestMethod; remaining args go to install.ps1.
run() {
    local rest="$1"; shift
    USERPROFILE="$home" LOCALAPPDATA="$home" "$pwsh_bin" -NoProfile -Command "
        function Invoke-RestMethod { $rest }
        function Invoke-WebRequest { throw 'stub: no download' }
        & '$ps1' $*" 2>&1 || true
}

out=$(run '[pscustomobject]@{ tag_name = "v9.8.7" }')
grep -q 'Latest stable release: v9.8.7' <<<"$out"
grep -q 'Downloading rgaa (v9.8.7)' <<<"$out"

out=$(run 'throw "api down"')
grep -q 'Could not resolve the latest stable release' <<<"$out"
if grep -q 'Downloading rgaa' <<<"$out"; then echo 'resolution failure must stop the installer' >&2; exit 1; fi

# A prerelease-looking answer is not a stable tag.
out=$(run '[pscustomobject]@{ tag_name = "latest" }')
grep -q 'Could not resolve the latest stable release' <<<"$out"

out=$(RGAA_VERSION=v1.2.3 run 'throw "must not be called"')
grep -q 'Downloading rgaa (v1.2.3)' <<<"$out"

out=$(run 'throw "must not be called"' -Version latest)
grep -q 'Downloading rgaa (latest)' <<<"$out"

echo "install.ps1 version resolution: ok"
