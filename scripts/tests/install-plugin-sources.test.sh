#!/usr/bin/env bash
# Exercise installer source selection without running third-party plugins.
set -euo pipefail
repo="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

package=rgaa-rs/plugins/holo-agency-codex
marketplace=.agents/plugins/marketplace.json
fixture() {
    local root="$1" label="$2"
    mkdir -p "$root/$package/.codex-plugin" "$root/$package/skills/agency" "$root/rgaa-rs/plugins/holo-agency/.claude-plugin" "$root/rgaa-rs/plugins/holo-agency/commands" "$root/rgaa-rs/plugins/holo-agency/skills/agency" "$root/.agents/plugins" "$root/.claude-plugin"
    printf '{"mcpServers":{"rgaa-mcp":{"args":["%s"]}}}\n' "$label" > "$root/$package/.mcp.json"
    printf '{"name":"%s"}\n' "$label" > "$root/$package/.codex-plugin/plugin.json"
    printf '{"name":"%s"}\n' "$label" > "$root/$marketplace"
    printf '{"name":"holo-rgaa","plugins":[{"name":"holo-agency"}]}\n' > "$root/.claude-plugin/marketplace.json"
    printf '{"mcpServers":{"rgaa-mcp":{}}}\n' > "$root/rgaa-rs/plugins/holo-agency/.mcp.json"
    printf '{"name":"holo-agency"}\n' > "$root/rgaa-rs/plugins/holo-agency-codex/.codex-plugin/plugin.json"
}
fixture "$tmp/project" project
fixture "$tmp/local checkout" local
fixture "$tmp/Holo-RGAA-fixture" distribution
tar -czf "$tmp/distribution.tar.gz" -C "$tmp" Holo-RGAA-fixture
mkdir -p "$tmp/codex"
cat > "$tmp/codex/config.toml" <<'TOML'
[marketplaces.holo-rgaa-codex]
source_type = "local"
source = "/obsolete"

[plugins."rgaa-accessibility-codex@holo-rgaa-codex"]
enabled = true
TOML

run_installer() (
    cd "$tmp/project"
    CODEX_HOME="$tmp/codex"
    RGAA_VERSION=v1.2.3
    source <(sed '$d' "$repo/install.sh")
    CODEX_MARKETPLACE_DIR="$tmp/marketplace"
    detect_platform() { echo linux-x86_64; }
    download_and_install() { :; }
    install_obscura() { :; }
    create_user_env() { :; }
    install_claude_desktop() { :; }
    create_default_config() { :; }
    verify_install() { :; }
    PLUGIN_DIR="$tmp/no-legacy-plugin"
    LEGACY_PLUGIN_DIR="$tmp/no-legacy-audit"
    curl() {
        printf '%s\n' "$4" >> "$tmp/downloads"
        [[ "${FAIL_SOURCES:-0}" = 0 ]] && cp "$tmp/distribution.tar.gz" "$3"
    }
    claude() {
        [[ "$PWD" != "$tmp/project" ]] || return 1
        printf '%s\n' "$*" >> "$tmp/claude"
        [[ "$1 $2 $3" != 'plugin marketplace add' || "${FAIL_SOURCES:-0}" = 0 ]]
    }
    main "$@"
)

run_installer
grep -Fx 'https://codeload.github.com/jamon8888/Holo-RGAA/tar.gz/v1.2.3' "$tmp/downloads"
grep -Fx 'plugin marketplace add jamon8888/Holo-RGAA#v1.2.3 --scope user' "$tmp/claude"
grep -Fx 'plugin install holo-agency@holo-rgaa --scope user' "$tmp/claude"
grep -q distribution "$tmp/marketplace/$marketplace"
grep -q distribution "$tmp/codex/plugins/cache/holo-rgaa-codex/holo-agency/local/.mcp.json"
grep -Fx 'enabled = true' "$tmp/codex/config.toml"
if grep -q 'rgaa-accessibility-codex@holo-rgaa-codex' "$tmp/codex/config.toml"; then
    echo 'legacy Codex plugin remains enabled after Holo Agency installation' >&2
    exit 1
fi

: > "$tmp/downloads"
: > "$tmp/claude"
run_installer --local-plugins '../local checkout'
[[ ! -s "$tmp/downloads" ]]
grep -Fx "plugin marketplace add $tmp/local checkout --scope user" "$tmp/claude"
grep -q local "$tmp/marketplace/$marketplace"
grep -q local "$tmp/codex/plugins/cache/holo-rgaa-codex/holo-agency/local/.mcp.json"

: > "$tmp/claude"
FAIL_SOURCES=1 run_installer
if grep -Eq '^plugin (install|marketplace update) ' "$tmp/claude"; then
    echo 'Claude plugin installed or updated after source registration failed' >&2
    exit 1
fi
grep -q '^mcp add rgaa-mcp --scope user ' "$tmp/claude"
grep -q local "$tmp/marketplace/$marketplace"

if run_installer --local-plugins "$tmp"; then
    echo 'Invalid local checkout was accepted' >&2
    exit 1
fi
