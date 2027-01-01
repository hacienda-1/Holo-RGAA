#!/usr/bin/env bash
# Auto-test de scripts/agency/acceptance.sh (#996) : contrat du registre d'acceptation,
# déterminisme, comptes synthétiques isolés, et vérification réellement exécutée
# des contrats de distribution (fail-closed).
set -euo pipefail
# Keep this harness's Python assertions enabled in optimized environments.
unset PYTHONOPTIMIZE

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
script="$root/scripts/agency/acceptance.sh"

if grep -Fq $'\u2019' "$script"; then
  echo "FAIL: acceptance script contains a Unicode apostrophe"
  exit 1
fi

w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT

out="$w/acceptance-record.json"
PATH_ORIG=$PATH
bash "$script" "$out" >/dev/null 2>"$w/stderr"

python3 - "$out" <<'PY'
import json, sys

record = json.load(open(sys.argv[1], encoding="utf-8"))
assert record["scenario"] == "france-first-agency"
assert record["fixture_mode"] is True
assert record["network"] is False
assert record["real_client_data"] is False
assert record["host_matrix"] == "docs/agency/host-matrix.md"
assert len(record["accounts"]) == 2
assert len(set(record["accounts"])) == 2
assert all("fixture" in account for account in record["accounts"])
assert record["outputs_retained"] == [sys.argv[1]]
assert record["distribution_contract"]["status"] == "verified"
assert record["distribution_contract"]["checks"] == [
    "scripts/check-holo-agency-contract.py",
    "scripts/test-pack-mcpb.sh",
]
steps = record["steps"]
assert steps, "acceptance ledger must retain its product steps"
for step in steps:
    assert step["status"] == "blocked", step
    assert step["reason"].strip(), step
install_step = next(step for step in steps if step["name"] == "install-holo-agency")
assert install_step["reason"] == "requires clean-host install and host validation", install_step
assert "#1018" not in install_step["reason"], install_step
PY

grep -Fq 'test(org_isolation_stale_children_hash_and_cascade)' \
  "$root/.github/workflows/ci.yml" || {
  echo "FAIL: PostgreSQL CI filter dropped the storage isolation test"
  exit 1
}

grep -Fq 'bash scripts/agency/acceptance.sh agency-acceptance-record.json' \
  "$root/.github/workflows/ci.yml" || {
  echo "FAIL: CI does not retain the acceptance record"
  exit 1
}
grep -Fq 'shellcheck -S warning install.sh scripts/tests/install-ps1-version.test.sh scripts/diag-disque-basemind.sh scripts/tests/diag-disque-basemind.test.sh scripts/agency/acceptance.sh scripts/tests/agency-acceptance.test.sh' \
  "$root/.github/workflows/ci.yml" || {
  echo "FAIL: CI does not shellcheck the acceptance scripts"
  exit 1
}
grep -Fq 'bash -n install.sh && bash -n scripts/agency/acceptance.sh && bash -n scripts/tests/agency-acceptance.test.sh' \
  "$root/.github/workflows/ci.yml" || {
  echo "FAIL: CI does not parse the acceptance scripts"
  exit 1
}
grep -Fq 'name: agency-acceptance-record' "$root/.github/workflows/ci.yml" || {
  echo "FAIL: CI does not upload the acceptance record"
  exit 1
}

# Déterminisme : deux exécutions avec le même chemin produisent les mêmes octets.
cp "$out" "$w/first.json"
bash "$script" "$out" >/dev/null 2>"$w/stderr"
cmp -s "$w/first.json" "$out" || { echo "FAIL: acceptance record is not deterministic"; exit 1; }

# Fail-closed : si le contrat de distribution échoue, le script ne doit pas
# produire un enregistrement « verified ».
mkdir -p "$w/bin"
real_python=$(command -v python3)
printf '{"distribution_contract":{"status":"verified"}}\n' > "$w/should-fail.json"
cp "$w/should-fail.json" "$w/should-fail.expected"
cat >"$w/bin/python3" <<S
#!/usr/bin/env bash
for arg in "\$@"; do
  if [[ \$arg == *check-holo-agency-contract.py* ]]; then exit 1; fi
done
exec "$real_python" "\$@"
S
chmod +x "$w/bin/python3"
if PATH="$w/bin:$PATH_ORIG" bash "$script" "$w/should-fail.json" >/dev/null 2>&1; then
  echo "FAIL: acceptance succeeded with a failing distribution contract"
  exit 1
fi
cmp -s "$w/should-fail.expected" "$w/should-fail.json" || {
  echo "FAIL: existing output was changed despite failing contract"
  exit 1
}

rm "$w/bin/python3"
cat >"$w/bin/python3" <<S
#!/usr/bin/env bash
if [[ -n \${PYTHONOPTIMIZE:-} ]]; then exit 1; fi
exec "$real_python" "\$@"
S
chmod +x "$w/bin/python3"
if ! PYTHONOPTIMIZE=1 PATH="$w/bin:$PATH_ORIG" bash "$script" "$w/optimized.json" >/dev/null 2>&1; then
  echo "FAIL: acceptance did not neutralize PYTHONOPTIMIZE"
  exit 1
fi
test -s "$w/optimized.json" || { echo "FAIL: optimized-environment record was not written"; exit 1; }

rm "$w/bin/python3"
real_bash=$(command -v bash)
cat >"$w/bin/bash" <<S
#!/bin/bash
for arg in "\$@"; do
  if [[ \$arg == scripts/test-pack-mcpb.sh || \$arg == */scripts/test-pack-mcpb.sh ]]; then exit 1; fi
done
exec "$real_bash" "\$@"
S
chmod +x "$w/bin/bash"
if PATH="$w/bin:$PATH_ORIG" "$real_bash" "$script" "$w/should-fail-pack.json" >/dev/null 2>&1; then
  echo "FAIL: acceptance succeeded with a failing package contract"
  exit 1
fi
test ! -e "$w/should-fail-pack.json" || { echo "FAIL: record written despite failing package contract"; exit 1; }

echo "Agency acceptance ledger tests passed"
