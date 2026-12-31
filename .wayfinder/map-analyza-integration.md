# Wayfinder Map: Analyza → Angelfish Integration

## Destination

Identify and adopt the **deep modules** from the Analyza codebase that add leverage to the Angelfish multi-audit engine — modules whose interface hides substantial statistical/ML rigor behind a small seam, enabling Angelfish to quantify uncertainty, gate LLM verdicts, and expose MCP tools safely.

## Notes

- **Domain**: Accessibility audit engine (RGAA 106 criteria) ← Marketing mix modeling (MMM)
- **Skills to consult**: `codebase-design` (deep modules, seams), `m04-zero-cost` (generics/traits), `m06-error-handling`, `m07-concurrency`, `m10-performance`
- **Standing preferences**:
  - Prefer pure Rust, no Python deps (angelfish already has `rgaa-holo` for LLM)
  - No vendoring of `meridian` (50k LOC) — extract patterns, not the engine
  - Each adoption must pass the **deletion test**: if removed, does complexity reappear at call sites?
  - Interfaces must be testable without I/O (accept dependencies, return results)
- **Tracker**: Local markdown (`.wayfinder/`)

## Decisions so far

- **[MCP Tool Packs](ticket-mcp-tool-packs.md)**: Implemented `RGAA_TOOL_PACKS` env var with 6 packs (`core`, `a11y`, `seo`, `eaa`, `account`, `research`). Tools not in enabled packs are never listed or callable. All 122 library tests pass. See ticket for implementation details.
- **[Convergence Gate](ticket-convergence-gate.md)**: Implemented `rgaa-convergence` crate with F5-style gate (RHat → ESS → Divergence) for LLM verdicts. 7 tests pass. See ticket for integration pattern.
- **[Weekly Block Bootstrap](ticket-bootstrap-uncertainty.md)**: Implemented `rgaa-uncertainty` crate porting Analyza's `bootstrap_proposal` to emit `gain_positive_share` (P(Pass) across resamples) per criterion. Gate at 90%. 11 tests pass. See ticket for integration pattern.
- **[Context Seam](ticket-context-seam.md)**: Implemented `rgaa.context/v1` schema + loader in `rgaa-core` mirroring Analyza's `pulse_context.rs`. Strict schema pinning, typed rejection, non-fatal, integrated via `CrawlConfig.context_path` → Orchestrator → `AuditResult.context`. 7 tests pass.
- **[Chronological Holdout](ticket-chronological-holdout.md)**: Implemented `rgaa-analysis/src/holdout.rs` validating deterministic probes against held-out page sample (Analyza `model.rs:116-126`). Probe MAE vs flat baseline MAE on test split. 7 tests pass. Integration TODO pending label store.

## Not yet specified

### Medium-leverage candidates

6. **Deterministic RNG for reproducible verdicts** — Analyza's `SplitMix64` in `uncertainty.rs` for bootstrap; apply to LLM call seeding, probe ordering, test sampling.

7. **F3 eligibility floors for criteria** — Per-criterion "enough evidence to auto-verify" gates (nonzero days → min pages audited, median spend → min violation density). Analogous to channel eligibility.

### Low-leverage / out of scope (pre-ruled)

- Full Bayesian MMM (`bayes/`, `vendor/meridian/`) — no spend/response curves in accessibility
- Platform ad adapters (`meta/`, `google/`, `tiktok/`, `linkedin/`) — angelfish uses CDP/Obscura
- Mutation plans / budget holdouts — angelfish produces reports, doesn't mutate campaigns

## Out of scope

- *None yet — will graduate from fog as decisions land*