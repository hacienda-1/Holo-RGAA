# Ticket: Convergence Gate for LLM Verdicts

## Question

Can Analyza's F5 convergence gate (`evaluate_convergence` with rank-normalized R-hat, ESS bulk, NUTS divergence rate) be adapted to gate `rgaa-holo` / `rgaa-agent` IA_ASSISTE verdicts?

**Interface implemented:**
```rust
// rgaa-convergence/src/lib.rs (new crate)
pub struct ConvergenceVerdict {
    pub converged: bool,
    pub failure: Option<ConvergenceFailure>, // RHat | EssBulk | Divergences
    pub gated_max_r_hat: f64,
    pub gated_min_ess_bulk: f64,
}

pub fn evaluate_convergence(
    results: &ChainResults,
    config: &ConvergenceConfig,
) -> ConvergenceVerdict

pub fn check_convergence(
    criterion_id: &str,
    chain_results: Vec<ChainResult>,
    config: &ConvergenceConfig,
) -> ConvergenceVerdict
```

**Adaptation from Analyza F5 gate:**
| Analyza (MCMC) | Angelfish (LLM) |
|----------------|-----------------|
| `rank_r_hat` | self-consistency score across n=4 LLM calls (variance of verdict scores) |
| `rank_ess_bulk` | effective sample size of verdict distribution (entropy-based) |
| `divergence_rate` | refusal / parse-failure rate |

**Gate order (same as F5):** RHat → ESS → Divergence

## Resolution

**Implemented and verified.** Created new crate `rgaa-convergence` (~300 LOC):

- `ChainResult` — single chain verdict + confidence + divergence flag
- `ChainResults` — aggregated results with `self_consistency()`, `ess_bulk()`, `divergence_rate()`
- `ConvergenceConfig` — thresholds (defaults: R-hat ≤ 1.01, ESS ≥ 4.0, divergence ≤ 5%)
- `evaluate_convergence()` — F5-style gate: RHat → ESS → Divergence
- `check_convergence()` — main entry point for callers

**Tests (7 pass):**
- `perfect_agreement_converges` — 4 identical verdicts pass all gates
- `split_votes_fail_r_hat` — 2 Pass + 2 Fail fails at RHat gate
- `low_ess_fails_rhat_first` — 3 Pass + 1 NeedsReview fails at RHat gate (gate order)
- `ess_fails_when_rhat_passes` — 2 Pass + 2 divergent passes RHat, fails at ESS gate
- `high_divergence_fails_ess_first` — 2 Pass + 2 divergent passes RHat, fails at ESS gate
- `divergence_fails_when_rhat_ess_pass` — custom config, passes RHat+ESS, fails at divergence
- `single_chain_insufficient` — 1 chain fails at RHat gate

**Deletion test:** PASS — if removed, callers would need ad-hoc confidence thresholds (currently none exist for IA_ASSISTE).

## Integration

Add to workspace, then in `rgaa-agent`:
```rust
use rgaa_convergence::{check_convergence, ChainResult, ConvergenceConfig};

let config = ConvergenceConfig::default();
for criterion in criteria {
    let chain_results: Vec<ChainResult> = (0..4).map(|_| {
        let response = holo_client.evaluate(prompt).await?;
        // parse response into ChainResult
    }).collect();
    let verdict = check_convergence(criterion.id, chain_results, &config);
    if !verdict.converged {
        // Mark as NeedsReview instead of auto-verify
    }
}
```

All 122 library tests pass across workspace.