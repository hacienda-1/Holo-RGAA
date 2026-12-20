#!/usr/bin/env python3
"""Check agency plugin catalogs, MCP declarations, and release versions."""

import json
from pathlib import Path
import re
import argparse
import runpy

ROOT = Path(__file__).resolve().parent.parent
AGENCY = ROOT / "rgaa-rs/plugins/holo-agency"
CODEX = ROOT / "rgaa-rs/plugins/holo-agency-codex"


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def check_mcp(path):
    server = read(path)["mcpServers"]["rgaa-mcp"]
    assert server["type"] == "stdio" and server["command"] == "rgaa-mcp", path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release-version", help="tag that must match the MCP crate version")
    args = parser.parse_args()
    cargo = (ROOT / "rgaa-rs/crates/rgaa-mcp/Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^version = "([^\"]+)"', cargo, re.MULTILINE).group(1)
    if args.release_version and args.release_version != "latest":
        assert args.release_version.removeprefix("v") == version, (
            f"release tag {args.release_version} does not match rgaa-mcp {version}"
        )

    claude = read(ROOT / ".claude-plugin/marketplace.json")
    claude_plugins = {plugin["name"]: plugin for plugin in claude["plugins"]}
    assert {"holo-agency", "holo-prospection"} <= claude_plugins.keys()
    agency_entry = claude_plugins["holo-agency"]
    manifest = read(AGENCY / ".claude-plugin/plugin.json")
    assert agency_entry["source"] == "./rgaa-rs/plugins/holo-agency"
    assert agency_entry["version"] == manifest["version"] == version
    assert not manifest.get("dependencies")
    assert manifest["commands"] == "./commands/" and manifest["skills"] == "./skills/"
    check_mcp(AGENCY / ".mcp.json")
    commands = {path.name for path in (AGENCY / "commands").glob("*.md")}
    assert {"onboarding.md", "audit.md", "brief.md"} <= commands
    skills = {path.parent.name for path in (AGENCY / "skills").glob("*/SKILL.md")}
    assert {"agency"} <= skills

    codex_catalog = read(ROOT / ".agents/plugins/marketplace.json")
    codex_plugins = {plugin["name"]: plugin for plugin in codex_catalog["plugins"]}
    assert {"holo-agency", "rgaa-accessibility-codex"} <= codex_plugins.keys()
    codex_entry = codex_plugins["holo-agency"]
    codex_manifest = read(CODEX / ".codex-plugin/plugin.json")
    assert codex_entry["source"]["path"] == "./rgaa-rs/plugins/holo-agency-codex"
    assert codex_manifest["name"] == "holo-agency" and codex_manifest["version"] == version
    assert codex_manifest["skills"] == "./skills/" and codex_manifest["mcpServers"] == "./.mcp.json"
    assert (CODEX / "skills/agency/SKILL.md").is_file()
    check_mcp(CODEX / ".mcp.json")

    package = read(ROOT / "manifest.json")
    assert package["name"] == "holo-agency" and package["version"] == version
    assert package["server"]["type"] == "binary"
    assert package["server"]["entry_point"] == "bin/rgaa-mcp"
    assert package["server"]["mcp_config"]["command"] == "${__dirname}/bin/rgaa-mcp"
    assert set(package["compatibility"]["platforms"]) == {"linux", "darwin", "win32"}
    targets = runpy.run_path(str(ROOT / "scripts/pack-mcpb.py"))["TARGETS"]
    assert set(targets) == {
        "x86_64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    }
    print(f"Holo Agency contracts and MCP version {version} passed")


if __name__ == "__main__":
    main()
