# Ticket: Chronological Holdout for Deterministic Probes

## Question

Adapt Analyza's chronological holdout (`model.rs:116-126`) to validate axe-core / gap-fix probe predictions against a held-out page sample. If a probe's prediction on recent pages doesn't beat a flat baseline, mark criterion `NeedsReview` instead of `Pass`.

**Interface to design:**
```rust
// rgaa-analysis/src/holdout.rs (new module)
pub struct HoldoutConfig {
    pub train_fraction: f64,      // 0.75 default
    pub baseline: Baseline,       // FlatAverage | PreviousPeriod
    pub min_pages: usize,         // 10 default
}

pub fn validate_probe(
    probe_id: &str,
    page_results: &[PageResult],  // chronological order
    config: &HoldoutConfig,
) -> Result<ProbeValidation, String> {
    // Split at train_fraction
    // Fit probe on train, predict on test
    // Compare MAE vs baseline MAE
    // Return ProbeValidation { passes: bool, probe_mae, baseline_mae, ... }
}

pub enum ProbeValidation {
    Passes { margin: f64 },
    Fails { probe_mae: f64, baseline_mae: f64 },
    InsufficientData { pages: usize },
}
```

**Integration point:** `rgaa-orchestrator::pipeline::assemble_page_audit` → after probe results merged, before `validate_automatic_verdict_coverage`

**Decision required:** Which probes get validated? Only deterministic ones with historical ground truth (axe-core violations → manual audit labels). Deletion test: if removed, do bad probes silently pass?

## Notes

- Source: `analyza/crates/core/src/budget/model.rs:116-126` (holdout split, `calibrate_hill_least_squares`, `mean_abs_error` vs flat baseline)
- Requires ground-truth labels — only works for criteria with historical manual audit data
- Skills: `codebase-design`, `m09-domain` (ProbeValidation as domain type), `m06-error-handling`
- Blocking: Needs historical audit labels store (may not exist yet → fog)

## Type of ticket

`research` — investigate label availability, feasibility