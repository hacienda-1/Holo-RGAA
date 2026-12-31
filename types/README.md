# @holo-rgaa/mcp-types

TypeScript types for the RGAA backend:

- **MCP tools** — `rgaa-mcp` over stdio, `rgaa-mcp-http` over `POST /mcp`
- **REST API** — `rgaa-api`

## Layout

| File | Origin |
|---|---|
| `schemas.json` | **Committed.** MCP catalogue dumped by `dump-tool-schemas`; republished under the release tag |
| `src/tools.d.ts` | **Generated and committed** from `schemas.json` |
| `src/protocol.d.ts` | Hand-written — the JSON-RPC envelope is defined by the transport |
| `src/rest.d.ts` | Hand-written — the axum handlers have no schemars source |
| `analysis-schemas.json` | *Planned* — to be generated from `rgaa-analysis` (P-00 §5); that crate does not exist yet |
| `colorvision-matrices.json` | *Planned* — to be generated from `rgaa-analysis-colorvision` (P-02 §6); that crate does not exist yet |

`tools.d.ts` is generated on purpose. The tool arguments are declared once,
in Rust; a hand-written copy is a second declaration that nothing keeps in
step, and a stale *type* is worse than a stale doc because it compiles. This
repo has already shipped that failure — plugin docs describing three tools
for a six-tool server, three of them under names no server has ever
registered (#161).

In `schemas.json`, `tools` contains the canonical catalog before profile,
licence and HTTP persona filtering. Use live `tools/list` for availability.
For `protocolVersion` 2025-03-26, each entry includes `inputSchema` and only
advertises `outputSchema` for object outputs, as on stdio and HTTP.
`aliases` keeps legacy call signatures separate for TypeScript clients.

## Regenerating

```bash
(cd rgaa-rs && cargo run -p rgaa-mcp --bin dump-tool-schemas) > types/schemas.json
python3 scripts/generate-ts-types.py
```

`schemas.json` and `src/tools.d.ts` are **committed**. The generator reads
only `schemas.json`, so `python3 scripts/generate-ts-types.py` reproduces
`tools.d.ts` offline, without building the server.

The `ts-types` job in `ci.yml` regenerates both files from the server on every
PR that touches `rgaa-mcp`, `rgaa-analysis`, `types/` or the generator, and
fails on any difference (also on master). When it fails it uploads the
regenerated files as the `ts-types-generated` artifact: commit them, no local
build needed. `release.yml` regenerates from the binary it publishes, so the
published package matches the released server.

## Versioning

`version` here is a committed placeholder (`0.0.0`), overwritten at publish
time from the release tag by `.github/workflows/release.yml`. Do not
hand-edit it expecting it to be what ships — a hand-maintained version is a
version that is wrong on the release where it matters.
