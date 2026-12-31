//! LLM Convergence Gate for IA_ASSISTE Verdicts
//!
//! Adapted from Analyza's F5 convergence gate (rank-normalized R-hat, ESS bulk,
//! NUTS divergence rate) to gate `rgaa-holo` / `rgaa-agent` IA_ASSISTE verdicts.
//!
//! The gate evaluates multiple LLM "chains" (independent calls with different
//! seeds/temperatures) for the same criterion and only allows auto-verify when:
//! 1. Self-consistency (analogous to R-hat) <= threshold
//! 2. Effective sample size of verdict distribution >= threshold
//! 3. Refusal/parse-failure rate <= threshold
//!
//! Pure computation: no I/O, deterministic, unit-testable without a live LLM.

use rgaa_core::{CriterionStatus, RgaaError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Thresholds for the convergence gate (configurable via `ConvergenceConfig`).
pub const DEFAULT_MAX_R_HAT: f64 = 1.01;     // Self-consistency: 99% agreement
pub const DEFAULT_MIN_ESS_BULK: f64 = 4.0;   // At least 4 effective chains
pub const DEFAULT_MAX_DIVERGENCE_RATE: f64 = 0.05; // 5% refusal/parse failure

/// Configuration for the convergence gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvergenceConfig {
    /// Maximum allowed self-consistency (R-hat analog).
    /// 1.0 = perfect agreement; higher = more variance between chains.
    pub max_r_hat: f64,
    /// Minimum effective sample size of the verdict distribution.
    /// Higher = more reliable consensus.
    pub min_ess_bulk: f64,
    /// Maximum tolerated refusal/parse-failure rate.
    pub max_divergence_rate: f64,
    /// Number of independent LLM chains to run per criterion.
    pub n_chains: usize,
}

impl Default for ConvergenceConfig {
    fn default() -> Self {
        Self {
            max_r_hat: DEFAULT_MAX_R_HAT,
            min_ess_bulk: DEFAULT_MIN_ESS_BULK,
            max_divergence_rate: DEFAULT_MAX_DIVERGENCE_RATE,
            n_chains: 4,
        }
    }
}

/// Why the convergence gate refused the verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConvergenceFailure {
    /// Self-consistency (R-hat analog) above threshold.
    RHat { max_r_hat: f64, parameter: Option<String> },
    /// Effective sample size (ESS bulk analog) below threshold.
    EssBulk { min_ess_bulk: f64 },
    /// Refusal/parse-failure rate above threshold.
    Divergences { divergences: usize, rate: f64 },
}

/// The convergence verdict: pure, deterministic, unit-testable without a live LLM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvergenceVerdict {
    pub converged: bool,
    pub failure: Option<ConvergenceFailure>,
    /// The worst self-consistency (R-hat) across gated chains.
    pub gated_max_r_hat: f64,
    /// The best effective sample size (ESS bulk) across gated chains.
    pub gated_min_ess_bulk: f64,
}

/// A single chain's evaluation result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainResult {
    /// The verdict returned by this chain.
    pub verdict: CriterionStatus,
    /// The confidence score (0.0-1.0).
    pub confidence: f64,
    /// Whether this chain refused or failed to parse.
    pub is_divergent: bool,
}

/// Aggregated results across all chains for one criterion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainResults {
    pub criterion_id: String,
    pub results: Vec<ChainResult>,
}

impl ChainResults {
    /// Number of non-divergent results.
    pub fn valid_count(&self) -> usize {
        self.results.iter().filter(|r| !r.is_divergent).count()
    }

    /// Total number of results.
    pub fn total_count(&self) -> usize {
        self.results.len()
    }

    /// Compute self-consistency (R-hat analog): 1.0 = perfect agreement.
    /// Uses the variance of verdicts across valid chains.
    pub fn self_consistency(&self) -> f64 {
        let valid: Vec<_> = self.results.iter().filter(|r| !r.is_divergent).collect();
        let n = valid.len() as f64;
        if n < 2.0 {
            return f64::INFINITY;
        }

        // Map verdicts to numeric scores for variance calculation
        let scores: Vec<f64> = valid.iter().map(|r| verdict_to_score(r.verdict.clone())).collect();
        let mean = scores.iter().sum::<f64>() / n;
        let variance = scores.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / (n - 1.0);

        // R-hat analog: 1.0 + scaled variance
        // Perfect agreement (variance=0) -> 1.0
        // Max variance (split votes) -> ~2.0
        1.0 + variance * 2.0
    }

    /// Compute effective sample size (ESS bulk analog).
    /// Based on entropy of the verdict distribution.
    pub fn ess_bulk(&self) -> f64 {
        let valid: Vec<_> = self.results.iter().filter(|r| !r.is_divergent).collect();
        let n = valid.len() as f64;
        if n == 0.0 {
            return 0.0;
        }

        // Count verdict frequencies using a Vec since CriterionStatus doesn't implement Hash
        let mut counts: Vec<(CriterionStatus, usize)> = Vec::new();
        for r in &valid {
            if let Some((_, count)) = counts.iter_mut().find(|(v, _)| *v == r.verdict) {
                *count += 1;
            } else {
                counts.push((r.verdict.clone(), 1));
            }
        }

        // Shannon entropy
        let entropy: f64 = counts
            .iter()
            .map(|(_, count)| {
                let p = *count as f64 / n;
                if p > 0.0 {
                    -p * p.ln()
                } else {
                    0.0
                }
            })
            .sum();

        // Max entropy = ln(k) for k categories
        // ESS = n * (1 - entropy/ln(k))
        let k = counts.len().max(1) as f64;
        let max_entropy = k.ln();
        if max_entropy <= 0.0 {
            return n;
        }
        n * (1.0 - entropy / max_entropy).max(0.0)
    }

    /// Divergence rate (refusal/parse failure rate).
    pub fn divergence_rate(&self) -> f64 {
        if self.results.is_empty() {
            return 0.0;
        }
        self.results.iter().filter(|r| r.is_divergent).count() as f64
            / self.results.len() as f64
    }
}

/// Map a criterion status to a numeric score for variance calculation.
fn verdict_to_score(status: CriterionStatus) -> f64 {
    match status {
        CriterionStatus::Pass => 1.0,
        CriterionStatus::Fail => 0.0,
        CriterionStatus::NotApplicable => 0.5,
        CriterionStatus::NeedsReview => -1.0,
        CriterionStatus::NotTested => -2.0,
        CriterionStatus::Error => -3.0,
    }
}

/// The F5-style gate: self-consistency <= threshold, ESS >= threshold,
/// divergence rate <= threshold.
pub fn evaluate_convergence(
    results: &ChainResults,
    config: &ConvergenceConfig,
) -> ConvergenceVerdict {
    let r_hat = results.self_consistency();
    let ess_bulk = results.ess_bulk();
    let divergence_rate = results.divergence_rate();

    // Gate 1: Self-consistency (R-hat analog)
    if !r_hat.is_finite() || r_hat > config.max_r_hat {
        return ConvergenceVerdict {
            converged: false,
            failure: Some(ConvergenceFailure::RHat {
                max_r_hat: r_hat,
                parameter: Some(results.criterion_id.clone()),
            }),
            gated_max_r_hat: r_hat,
            gated_min_ess_bulk: ess_bulk,
        };
    }

    // Gate 2: Effective sample size (ESS bulk analog)
    if !ess_bulk.is_finite() || ess_bulk < config.min_ess_bulk {
        return ConvergenceVerdict {
            converged: false,
            failure: Some(ConvergenceFailure::EssBulk { min_ess_bulk: ess_bulk }),
            gated_max_r_hat: r_hat,
            gated_min_ess_bulk: ess_bulk,
        };
    }

    // Gate 3: Divergence rate
    if divergence_rate > config.max_divergence_rate {
        let divergences = results.total_count() - results.valid_count();
        return ConvergenceVerdict {
            converged: false,
            failure: Some(ConvergenceFailure::Divergences {
                divergences,
                rate: divergence_rate,
            }),
            gated_max_r_hat: r_hat,
            gated_min_ess_bulk: ess_bulk,
        };
    }

    ConvergenceVerdict {
        converged: true,
        failure: None,
        gated_max_r_hat: r_hat,
        gated_min_ess_bulk: ess_bulk,
    }
}

/// High-level function: evaluate convergence given a list of chain results.
/// This is the main entry point - callers collect results from their LLM
/// backend and pass them here.
pub fn check_convergence(
    criterion_id: &str,
    chain_results: Vec<ChainResult>,
    config: &ConvergenceConfig,
) -> ConvergenceVerdict {
    let results = ChainResults {
        criterion_id: criterion_id.to_string(),
        results: chain_results,
    };
    evaluate_convergence(&results, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_results(verdicts: &[CriterionStatus], divergent: &[bool]) -> ChainResults {
        let results: Vec<ChainResult> = verdicts
            .iter()
            .zip(divergent.iter())
            .map(|(v, d)| ChainResult {
                verdict: v.clone(),
                confidence: 0.9,
                is_divergent: *d,
            })
            .collect();
        ChainResults {
            criterion_id: "test.1".to_string(),
            results,
        }
    }

    #[test]
    fn perfect_agreement_converges() {
        let results = make_results(
            &[CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Pass],
            &[false, false, false, false],
        );
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(verdict.converged);
        assert!((verdict.gated_max_r_hat - 1.0).abs() < 0.001);
        assert!((verdict.gated_min_ess_bulk - 4.0).abs() < 0.001);
    }

    #[test]
    fn split_votes_fail_r_hat() {
        // 2 Pass, 2 Fail -> max variance
        let results = make_results(
            &[CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Fail, CriterionStatus::Fail],
            &[false, false, false, false],
        );
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::RHat { .. })));
    }

    #[test]
    fn low_ess_fails_rhat_first() {
        // 3 Pass, 1 NeedsReview -> RHat fails first (max variance across 4 categories)
        let results = make_results(
            &[CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::NeedsReview],
            &[false, false, false, false],
        );
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        // Gate order: RHat -> ESS -> Divergence. This case fails at RHat gate first.
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::RHat { .. })));
    }

    #[test]
    fn ess_fails_when_rhat_passes() {
        // 2 Pass (valid), 2 Error (divergent) -> RHat passes (valid chains agree),
        // but ESS fails (only 2 valid chains -> ESS=2.0 < 4.0)
        let results = make_results(
            &[CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Error, CriterionStatus::Error],
            &[false, false, true, true],
        );
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        // RHat = 1.0 (valid chains agree), ESS = 2.0 < 4.0
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::EssBulk { .. })));
    }

    #[test]
    fn high_divergence_fails_ess_first() {
        // 2 Pass, 2 Error (divergent) -> RHat passes (valid chains agree), ESS fails (only 2 valid)
        let results = make_results(
            &[CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Error, CriterionStatus::Error],
            &[false, false, true, true],
        );
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        // Gate order: RHat -> ESS -> Divergence. Valid chains agree (RHat=1.0),
        // but only 2 valid chains -> ESS=2.0 < 4.0, fails at ESS gate.
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::EssBulk { .. })));
    }

    #[test]
    fn divergence_fails_when_rhat_ess_pass() {
        // Need a case where RHat passes, ESS passes, but divergence fails
        // Use 4 chains with 3 Pass (valid), 1 Error (divergent) -> divergence_rate=0.25 > 0.05
        // But valid=3 -> ESS might pass... Let's use a config with higher ESS threshold
        // Actually with 3 Pass: entropy=0, ESS=3.0 < 4.0 default. Need higher min_ess_bulk.
        // Let's use a case with many valid chains and high divergence.
        let results = make_results(
            &[
                CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Pass, CriterionStatus::Pass,
                CriterionStatus::Error, CriterionStatus::Error,
            ],
            &[false, false, false, false, true, true],
        );
        let config = ConvergenceConfig {
            max_r_hat: 1.01,
            min_ess_bulk: 2.0,  // Low enough for 4 valid chains to pass
            max_divergence_rate: 0.05,
            n_chains: 6,
        };
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        // 4 valid Pass chains: RHat=1.0, ESS=4.0 >= 2.0, but divergence=2/6=0.33 > 0.05
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::Divergences { .. })));
    }

    #[test]
    fn single_chain_insufficient() {
        let results = make_results(&[CriterionStatus::Pass], &[false]);
        let config = ConvergenceConfig::default();
        let verdict = check_convergence("test.1", results.results, &config);
        assert!(!verdict.converged);
        assert!(matches!(verdict.failure, Some(ConvergenceFailure::RHat { .. })));
    }
}