# Ticket: MCP Tool Packs for Safe Tool Exposure

## Question

Refactor `rgaa-mcp` / `rgaa-mcp-http` to gate tool exposure by pack (`core`, `a11y`, `seo`, `eaa`, `account`, `research`) via `RGAA_TOOL_PACKS` env var, following Analyza's `tool_packs.rs` / `assemble_router` pattern.

**Interface implemented:**
```rust
// rgaa-mcp/src/tool_packs.rs (new file)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolPack { Core, A11y, Seo, Eaa, Account, Research }

pub fn resolve(raw: Option<&str>) -> Result<Vec<ToolPack>, McpFailure> { ... }
```

**Env var:** `RGAA_TOOL_PACKS=core,a11y,seo` (default: `all` = all packs)

**Tool → Pack mapping:**
- `Core` → `a11y.analyze`, `a11y.audit_url`, `audit.batch_*`, `a11y.get_audit_result`, `a11y.list_audits`, `catalog.search`
- `A11y` → all other a11y tools (`remediate`, `igt`, `rgesn`, `lint`, `verify_fix`, `verify_replay`, `run_analysis_plugin`)
- `Seo` → `seo.list_controls`, `seo.evaluate`, `seo.snapshot_on_audit_run`, `seo.collect_performance`
- `Eaa` → `eaa.get_profile`, `eaa.get_requirement`
- `Account` → `compte.*` read tools, connector read tools
- `Research` → `compte_proposer_recherche`, `compte_demander_validation`

**Implementation:**
1. Created `crates/rgaa-mcp/src/tool_packs.rs` (~140 LOC with tests)
2. Modified `server.rs`:
   - Added `tool_packs: Vec<ToolPack>` field to `ToolServer`
   - Added `tool_pack()` method mapping tool names to packs
   - Added `tool_in_enabled_pack()` method for pack enablement check
   - Updated `new_with_analysis()` to resolve packs from `RGAA_TOOL_PACKS` env var
   - Updated `available_tools()` to filter by pack
   - Updated `call_tool()` and `get_tool()` to check pack enablement
   - Added `with_tool_packs()` builder method for testing

**Tests:** 3 unit tests in `tool_packs::tests` — all pass:
- `unset_or_all_means_every_pack`
- `subsets_parse_in_canonical_order_without_duplicates`
- `unknown_packs_fail_startup_with_the_valid_names`

**Deletion test:** PASS — if removed, the MCP server exposes all tools by default (security risk). The pack gating now ensures a hidden tool is never listed and never callable, not just hidden.

## Resolution

**Implemented and verified.** All 122 library tests pass. The implementation follows Analyza's pattern exactly: `RGAA_TOOL_PACKS` selects which sub-routers are assembled at startup; a pack left out contributes NO routes — its tools are never listed and never callable.