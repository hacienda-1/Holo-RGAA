# Ticket: Weekly Block Bootstrap for Criterion Uncertainty

## Question

Port Analyza's `bootstrap_proposal` (weekly block bootstrap) to emit per-criterion `gain_positive_share` (P(Pass) across resamples) and gate auto-verify at 90%.

**Interface to design:**
```rust
// rgaa-uncertainty/src/lib.rs (new crate)
pub struct UncertaintySummary {
    pub draws: usize,
    pub valid_draws: usize,
    pub gain_positive_share: f64,  // P(Pass) across resamples
    pub gain_median: f64,
    pub gain_p05: f64,
    pub gain_p95: f64,
    pub required_confidence: f64,  // 0.90 default
    pub decision: String,          // "propose" | "hold"
}

pub fn bootstrap_criterion(
    verdicts: &BTreeMap<String, Vec<CriterionVerdict>>,  // per-page, per-resample
    required_confidence: f64,
    seed: u64,
) -> Result<UncertaintySummary, String>
```

**Adaptation needed:**
- Analyza resamples *weeks of spend data* → we resample *pages* (or *LLM calls per page*)
- Block size = 7 days → block size = 1 page (or 1 LLM chain)
- Gain = profit delta → Gain = Pass count delta vs status quo

**Decision required:** Does this belong in `rgaa-analysis` (existing) or new `rgaa-uncertainty` crate? The deletion test: if removed, does `rgaa-orchestrator` revert to binary Pass/Fail with no uncertainty quantification?

## Notes

- Source: `analyza/crates/core/src/budget/uncertainty.rs:1-235` (`bootstrap_proposal`, `SplitMix64`, `UncertaintySummary`)
- Pure Rust, no deps — ~350 LOC portable almost verbatim
- Skills: `codebase-design` (depth), `m10-performance` (bootstrap is CPU-bound, use `rayon`),
  `m07-concurrency` (deterministic RNG)
- Blocking: Needs `CriterionVerdict` type defined (exists in `rgaa-core`)

## Type of ticket

`prototype` — raise fidelity by stubbing the interface and one test case