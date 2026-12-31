// Public entry point for @rgaa/types.
//
// `tools.d.ts` is GENERATED from `types/schemas.json` (committed, itself
// dumped from the server) by `python3 scripts/generate-ts-types.py`. The
// `ts-types` CI job fails when either file is stale. `rest.d.ts` and
// `protocol.d.ts` are hand-written, because the REST handlers and the
// JSON-RPC envelope have no schemars source to derive from.

export * from "./protocol";
export * from "./rest";
export * from "./tools";
