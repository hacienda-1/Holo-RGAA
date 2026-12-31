# Changelog

## Unreleased

### Changed

- **Breaking change** (#1034). Production stdio and HTTP servers now default to `minimal` for both discovery and calls. To restore the previous catalog, set `RGAA_MCP_PROFILE=developer` or pass `--profile developer` to `rgaa mcp-server` or `rgaa-mcp-http`. Tool names are unchanged. Embedded `ToolServer` constructors retain their existing behavior.
- `tools/list` (stdio and HTTP) no longer lists the 20 legacy un-namespaced aliases (`analyze`, `audit_url`, `compte_list`, … ; table in `groups::LEGACY_ALIASES`). The namespaced names (`a11y.analyze`, `compte.list_comptes_clients`, …) are the canonical catalogue. `ToolServer::tool_names()` goes from 59 to 39 names (40 with `dev-explore`, the only build that lists `explore`). No canonical tool changes behaviour ([#1035](https://github.com/hacienda-1/Holo-RGAA/issues/1035)).
- **Alias compatibility period**: aliases keep dispatching to the canonical handler, with the same licence decision, for at least two minor releases of `rgaa-mcp` after this change. Over HTTP an alias call answers with `Deprecation: true`, `X-Rgaa-Tool-Replacement: <canonical name>` and `result._meta.deprecation`. Their removal will be announced here before it happens. `compte_proposer_recherche` and `compte_demander_validation` have no namespaced twin and stay canonical.

### Added

- `compte.importer_piece` imports a file from the import directory into a dossier de mission (#564): real type check, 25 MiB limit, executables and macros refused, SHA-256, duplicate detection, new version instead of overwrite. The piece stays an unanalysed reference. Developer profile only; `ToolServer::tool_names()` now returns one more name.
- Mission dossier tools (#562): `dossier.creer`, `dossier.lister`, `dossier.rattacher_audit`, `dossier.noter_decision`, `dossier.journal`, in the `a11y` group and profile (not `minimal`, which stays at 8 tools). Local storage only; a decision requires `declared_actor` (free text, not authenticated), `reason` and `evidence_ref`. Refused over HTTP under per-account access control. `ToolServer::tool_names()` now returns five more names; `AuditStorageService::local_store` is a new defaulted method.
- Mission dossier tools (#562): `dossier.creer`, `dossier.lister`, `dossier.rattacher_audit`, `dossier.noter_decision`, `dossier.journal`, in the `a11y` group and profile (not `minimal`, which stays at 8 tools). Local storage only; a decision requires `declared_actor` (free text, not authenticated), `reason` and `evidence_ref`. Refused over HTTP under per-account access control. `ToolServer::tool_names()` now returns five more names; `AuditStorageService::local_store` is a new defaulted method.
- Mission dossier tools (#562): `dossier.creer`, `dossier.lister`, `dossier.rattacher_audit`, `dossier.noter_arbitrage`, `dossier.journal`, in the `a11y` group and profile (not `minimal`, which stays at 8 tools). Local storage only; a decision requires `declared_actor` (free text, not authenticated), `reason` and `evidence_ref`. Refused over HTTP under per-account access control. `ToolServer::tool_names()` now returns five more names; `AuditStorageService::local_store` is a new defaulted method.
- `compte.verifier_catalogue` checks an agency catalogue draft and its provenance (read-only, licence-exempt). `ToolServer::tool_names()` now returns one more name. A blank `RGAA_COMPTE_BASE_URL` or `RGAA_COMPTE_API_KEY` now counts as unset ([#1256](https://github.com/hacienda-1/Holo-RGAA/issues/1256)).

- Internal unique tool registry (`registry::TOOLS`): canonical name, group, availability, licence, handler and schema are declared once and drive discovery (`tools/list`, `available_tools`, `available_tool_names`) and admission. No wire change ([#1036](https://github.com/hacienda-1/Holo-RGAA/issues/1036)).
- `compte_proposer_levier` deposits a pending regulatory lever proposal for human review (PRD F-VEI-5, [#693](https://github.com/jamon8888/Holo-RGAA/issues/693)). It never writes the published registry. `ToolServer::tool_names()` now returns one more name.

## 0.2.0 - 2026-12-06

### Breaking changes

- `IgtStatus` adds `NotExecutable` and is now `#[non_exhaustive]`. Downstream Rust matches must handle future variants with a wildcard arm. The JSON response remains additive.

### Added

- `IgtResultDto::try_from_result` and `IgtResultsDto::try_from_results` reject unknown IGT statuses; the existing infallible conversions retain their legacy fallback.
- Keyboard IGT can report `not_executable` when Obscura cannot move focus with Tab, instead of reporting that no interactive elements exist. See [#623](https://github.com/jamon8888/Holo-RGAA/issues/623) and its focus-moving harness follow-up [#29](https://github.com/jamon8888/Holo-RGAA/issues/29).
