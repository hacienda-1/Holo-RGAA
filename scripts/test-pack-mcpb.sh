#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

python3 "$root/scripts/pack-mcpb.py" --dry-run --release-dir "$tmp/no-binaries" --output-dir "$tmp/out" > "$tmp/plan"
[[ "$(wc -l < "$tmp/plan")" -eq 4 ]]
grep -q 'x86_64-unknown-linux-gnu' "$tmp/plan"
grep -q 'x86_64-apple-darwin' "$tmp/plan"
grep -q 'aarch64-apple-darwin' "$tmp/plan"
grep -q 'x86_64-pc-windows-msvc' "$tmp/plan"
grep -q 'holo-agency-latest-x86_64-pc-windows-msvc.mcpb' "$tmp/plan"
[[ ! -e "$tmp/out" ]]

python3 - "$root/manifest.json" <<'PY'
import json, sys

m = json.load(open(sys.argv[1], encoding="utf-8"))
assert m["manifest_version"] == "0.1"
assert m["server"]["type"] == "binary"
assert set(m["user_config"]) == {"profile", "import_dir", "output_dir", "provider", "api_key", "model", "base_url", "compte_base_url", "compte_api_key", "catalogue", "leviers", "regles"}
assert m["user_config"]["api_key"]["sensitive"] is True
assert m["user_config"]["compte_api_key"]["sensitive"] is True
assert m["user_config"]["profile"]["default"] == "minimal"
config = m["server"]["mcp_config"]
for launch in (config, config["platform_overrides"]["win32"]):
    assert launch["env"]["RGAA_MCP_PROFILE"] == "${user_config.profile}"
assert m["user_config"]["provider"]["default"] == "ollama"
assert "RGAA_LLM_MODEL" in m["server"]["mcp_config"]["env"]
assert "RGAA_LLM_BASE_URL" in m["server"]["mcp_config"]["env"]
assert "RGAA_COMPTE_BASE_URL" in m["server"]["mcp_config"]["env"]
assert "RGAA_COMPTE_API_KEY" in m["server"]["mcp_config"]["env"]
assert "${user_config.import_dir}" in m["server"]["mcp_config"]["env"]["RGAA_SOURCE_MAP_ROOTS"]
import importlib.util
spec = importlib.util.spec_from_file_location("pack_mcpb", sys.argv[1].replace("manifest.json", "scripts/pack-mcpb.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
assert json.loads(module.manifest_for(False, "latest"))["version"] == "0.2.0"
assert json.loads(module.manifest_for(True, "v0.2.0"))["version"] == "0.2.0"
try:
    module.manifest_for(True, "v2.3.4")
except ValueError:
    pass
else:
    raise AssertionError("release tag drift was accepted")
assert json.loads(module.manifest_for(False, "latest"))["name"] == "holo-agency"
PY

python3 "$root/scripts/check-holo-agency-contract.py"

echo "MCPB dry-run and manifest structure checks passed"
