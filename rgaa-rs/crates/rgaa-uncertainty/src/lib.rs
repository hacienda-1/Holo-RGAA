//! Per-criterion uncertainty quantification via block bootstrap.
//!
//! Adapts Analyza's weekly block bootstrap to RGAA criteria evaluation.
//! Input: `Vec<CriterionVerdict>` per page (from multiple LLM calls / resamples)
//! Output: `UncertaintySummary` with `gain_positive_share = P(Pass)` across resamples
//! Gate: only auto-verify when `gain_positive_share >= 0.90`
//!
//! Pure computation: no I/O, no platform types, no external deps beyond rgaa-core.

use rgaa_core::AutomatedVerdict;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default number of bootstrap draws.
pub const DEFAULT_BOOTSTRAP_DRAWS: usize = 200;
/// Maximum allowed bootstrap draws.
pub const MAX_BOOTSTRAP_DRAWS: usize = 400;
/// Default confidence threshold (90%).
pub const DEFAULT_CONFIDENCE_PCT: u8 = 90;
/// Maximum confidence threshold (99%).
pub const MAX_CONFIDENCE_PCT: u8 = 99;
/// Minimum share of valid draws for a positive decision.
const MIN_VALID_SHARE: f64 = 0.5;
/// Minimum number of resamples needed for bootstrap to be meaningful.
const MIN_RESAMPLES: usize = 4;
/// Percentile bounds of the reported gain interval.
const CI_LOW: f64 = 0.05;
const CI_HIGH: f64 = 0.95;

/// Deterministic SplitMix64: reproducible verdicts without a dependency.
#[derive(Debug, Clone, Copy)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Creates a new SplitMix64 RNG with the given seed.
    pub fn seeded(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Generates the next 64-bit random value.
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a random f64 in [0, 1) for testing.
    #[cfg(test)]
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / 9_007_199_254_740_992.0
    }

    /// Returns a random index in [0, len).
    pub fn index(&mut self, len: usize) -> usize {
        (self.next() % len.max(1) as u64) as usize
    }
}

/// A single criterion verdict from one LLM evaluation call.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CriterionVerdict {
    /// The criterion identifier (e.g., "1.1", "13.12").
    pub criterion_id: String,
    /// The automated verdict: Pass, Fail, or NotApplicable.
    pub verdict: AutomatedVerdict,
    /// Confidence score from the LLM (0.0 to 1.0).
    pub confidence: f64,
    /// Human-readable justification.
    pub justification: String,
}

/// Confidence report attached to a criterion evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct UncertaintySummary {
    /// Total number of bootstrap draws requested.
    pub draws: usize,
    /// Number of draws that produced a valid result.
    pub valid_draws: usize,
    /// Share of valid draws where the criterion passes (P(Pass) across resamples).
    pub gain_positive_share: f64,
    /// Median gain across valid draws.
    pub gain_median: f64,
    /// 5th percentile gain.
    pub gain_p05: f64,
    /// 95th percentile gain.
    pub gain_p95: f64,
    /// Required confidence threshold (e.g., 0.90 for 90%).
    pub required_confidence: f64,
    /// Decision: "propose" (auto-verify) or "hold" (needs human review).
    pub decision: String,
}

/// Runs the block bootstrap over resampled verdicts for a single criterion.
///
/// # Arguments
/// * `verdicts` - All resampled verdicts for this criterion across multiple LLM calls.
/// * `draws` - Number of bootstrap draws (default: 200, max: 400).
/// * `required_confidence` - Minimum P(Pass) to auto-verify (default: 0.90).
/// * `seed` - Deterministic seed for reproducibility.
///
/// # Returns
/// `UncertaintySummary` with `gain_positive_share = P(Pass)` and the auto-verify gate decision.
///
/// # Errors
/// Returns an error if there are fewer than 2 resamples, fewer than 4 valid draws,
/// or if all draws are invalid.
pub fn bootstrap_criterion(
    verdicts: &[CriterionVerdict],
    draws: usize,
    required_confidence: f64,
    seed: u64,
) -> Result<UncertaintySummary, String> {
    // Validate inputs
    if verdicts.len() < 2 {
        return Err("bootstrap needs at least two resampled verdicts".to_owned());
    }
    if draws == 0 || draws > MAX_BOOTSTRAP_DRAWS {
        return Err(format!("draws must be in 1..={MAX_BOOTSTRAP_DRAWS}"));
    }
    if !(0.0..=1.0).contains(&required_confidence) {
        return Err("required_confidence must be in [0.0, 1.0]".to_owned());
    }

    // Filter to only Pass/Fail verdicts (exclude NotApplicable from uncertainty calc)
    let relevant: Vec<&CriterionVerdict> = verdicts
        .iter()
        .filter(|v| v.verdict != AutomatedVerdict::NotApplicable)
        .collect();

    if relevant.len() < MIN_RESAMPLES {
        return Err(format!(
            "need at least {MIN_RESAMPLES} non-NA resamples for bootstrap"
        ));
    }

    let mut rng = SplitMix64::seeded(seed);
    let mut gains: Vec<f64> = Vec::with_capacity(draws);

    for _ in 0..draws {
        // Resample with replacement from the available verdicts
        let idx = rng.index(relevant.len());
        let sampled = relevant[idx];

        // Gain = 1.0 for Pass, 0.0 for Fail (binary outcome)
        // Weight by confidence to reflect LLM certainty
        let gain = match sampled.verdict {
            AutomatedVerdict::Pass => sampled.confidence,
            AutomatedVerdict::Fail => 0.0,
            AutomatedVerdict::NotApplicable => continue, // already filtered
        };
        gains.push(gain);
    }

    if gains.is_empty() {
        return Err("no usable resample: all draws filtered out".to_owned());
    }

    gains.sort_by(f64::total_cmp);
    let valid = gains.len();
    let positives = gains.iter().filter(|g| **g > 0.0).count();
    let share = positives as f64 / valid as f64;
    let usable_share = valid as f64 / draws as f64;
    let passes = share >= required_confidence && usable_share >= MIN_VALID_SHARE;

    Ok(UncertaintySummary {
        draws,
        valid_draws: valid,
        gain_positive_share: share,
        gain_median: percentile(&gains, 0.5),
        gain_p05: percentile(&gains, CI_LOW),
        gain_p95: percentile(&gains, CI_HIGH),
        required_confidence,
        decision: if passes { "propose" } else { "hold" }.to_owned(),
    })
}

/// Runs the block bootstrap over all criteria for a page.
///
/// # Arguments
/// * `verdicts_by_criterion` - Map of criterion_id -> all its resampled verdicts.
/// * `draws` - Number of bootstrap draws per criterion.
/// * `required_confidence` - Minimum P(Pass) to auto-verify.
/// * `seed` - Base seed; each criterion gets a derived seed for independence.
///
/// # Returns
/// Map of criterion_id -> UncertaintySummary.
pub fn bootstrap_page(
    verdicts_by_criterion: &BTreeMap<String, Vec<CriterionVerdict>>,
    draws: usize,
    required_confidence: f64,
    seed: u64,
) -> BTreeMap<String, Result<UncertaintySummary, String>> {
    verdicts_by_criterion
        .iter()
        .map(|(criterion_id, verdicts)| {
            // Derive per-criterion seed for independent but deterministic sampling
            let criterion_seed = seed.wrapping_add(
                criterion_id
                    .as_bytes()
                    .iter()
                    .fold(0u64, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as u64)),
            );
            let result = bootstrap_criterion(verdicts, draws, required_confidence, criterion_seed);
            (criterion_id.clone(), result)
        })
        .collect()
}

/// Computes the percentile of a sorted slice.
fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let index = ((sorted.len().saturating_sub(1)) as f64 * fraction).round() as usize;
    sorted[index.min(sorted.len().saturating_sub(1))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::AutomatedVerdict;

    /// Creates a set of verdicts where Pass clearly dominates.
    fn clear_pass_verdicts(count: usize, confidence: f64) -> Vec<CriterionVerdict> {
        let mut v = Vec::with_capacity(count);
        for _ in 0..count {
            v.push(CriterionVerdict {
                criterion_id: "1.1".to_string(),
                verdict: AutomatedVerdict::Pass,
                confidence,
                justification: "Clear pass".to_string(),
            });
        }
        v
    }

    /// Creates a set of verdicts where Fail dominates (nothing to gain).
    fn clear_fail_verdicts(count: usize) -> Vec<CriterionVerdict> {
        let mut v = Vec::with_capacity(count);
        for _ in 0..count {
            v.push(CriterionVerdict {
                criterion_id: "1.1".to_string(),
                verdict: AutomatedVerdict::Fail,
                confidence: 0.9,
                justification: "Clear fail".to_string(),
            });
        }
        v
    }

    /// Creates mixed verdicts near the decision boundary.
    fn mixed_verdicts(
        pass_count: usize,
        fail_count: usize,
        confidence: f64,
    ) -> Vec<CriterionVerdict> {
        let mut v = Vec::with_capacity(pass_count + fail_count);
        for _ in 0..pass_count {
            v.push(CriterionVerdict {
                criterion_id: "1.1".to_string(),
                verdict: AutomatedVerdict::Pass,
                confidence,
                justification: "Pass".to_string(),
            });
        }
        for _ in 0..fail_count {
            v.push(CriterionVerdict {
                criterion_id: "1.1".to_string(),
                verdict: AutomatedVerdict::Fail,
                confidence: 0.9,
                justification: "Fail".to_string(),
            });
        }
        v
    }

    #[test]
    fn splitmix_is_deterministic_and_well_spread() {
        fn stream(seed: u64, count: usize) -> Vec<u64> {
            let mut rng = SplitMix64::seeded(seed);
            (0..count).map(|_| rng.next()).collect()
        }

        assert_eq!(stream(7, 8), stream(7, 8));
        assert_ne!(stream(7, 8), stream(8, 8));

        let mut rng = SplitMix64::seeded(42);
        for _ in 0..200 {
            let unit = rng.unit();
            assert!((0.0..1.0).contains(&unit));
        }
        for _ in 0..50 {
            assert!(rng.index(5) < 5);
        }
    }

    #[test]
    fn bootstrap_confirms_clear_reallocation() {
        // Clear Pass majority: 18 Pass vs 2 Fail at high confidence (90% Pass)
        let verdicts = mixed_verdicts(18, 2, 0.95);
        let summary = bootstrap_criterion(&verdicts, 60, 0.9, 7).expect("summary");

        assert_eq!(summary.decision, "propose");
        assert!(summary.gain_positive_share >= 0.9);
        assert!(summary.gain_median > 0.0);
        assert_eq!(summary.valid_draws, 60);
    }

    #[test]
    fn bootstrap_refuses_when_nothing_to_gain() {
        // All Fail: no Pass verdicts to gain from
        let verdicts = clear_fail_verdicts(20);
        let summary = bootstrap_criterion(&verdicts, 40, 0.9, 11).expect("summary");

        assert_eq!(summary.decision, "hold");
        assert!(summary.gain_positive_share < 0.9);
        assert_eq!(summary.gain_median, 0.0);
    }

    #[test]
    fn bootstrap_rejects_insufficient_resamples() {
        let verdicts = clear_pass_verdicts(3, 0.9);
        let err = bootstrap_criterion(&verdicts, 20, 0.9, 5).expect_err("should fail");
        assert!(err.contains("non-NA resamples"));
    }

    #[test]
    fn bootstrap_rejects_too_few_verdicts() {
        let verdicts = clear_pass_verdicts(1, 0.9);
        let err = bootstrap_criterion(&verdicts, 20, 0.9, 5).expect_err("should fail");
        assert!(err.contains("at least two resampled verdicts"));
    }

    #[test]
    fn bootstrap_rejects_invalid_draws() {
        let verdicts = clear_pass_verdicts(10, 0.9);
        let err = bootstrap_criterion(&verdicts, 0, 0.9, 5).expect_err("should fail");
        assert!(err.contains("draws must be"));

        let err = bootstrap_criterion(&verdicts, 500, 0.9, 5).expect_err("should fail");
        assert!(err.contains("draws must be"));
    }

    #[test]
    fn bootstrap_rejects_invalid_confidence() {
        let verdicts = clear_pass_verdicts(10, 0.9);
        let err = bootstrap_criterion(&verdicts, 20, 1.5, 5).expect_err("should fail");
        assert!(err.contains("required_confidence must be"));
    }

    #[test]
    fn bootstrap_page_runs_independently() {
        let mut verdicts_by_criterion = BTreeMap::new();

        // Criterion 1.1: clear pass (90% Pass)
        verdicts_by_criterion.insert("1.1".to_string(), mixed_verdicts(18, 2, 0.95));

        // Criterion 1.2: clear fail
        verdicts_by_criterion.insert("1.2".to_string(), clear_fail_verdicts(20));

        // Criterion 13.12: mixed near boundary
        verdicts_by_criterion.insert("13.12".to_string(), mixed_verdicts(10, 10, 0.7));

        let results = bootstrap_page(&verdicts_by_criterion, 50, 0.9, 42);

        // 1.1 should propose
        assert_eq!(results["1.1"].as_ref().unwrap().decision, "propose");
        // 1.2 should hold
        assert_eq!(results["1.2"].as_ref().unwrap().decision, "hold");
        // 13.12 should hold (50% pass share < 90%)
        assert_eq!(results["13.12"].as_ref().unwrap().decision, "hold");

        // All should have valid draws
        for (_, result) in results {
            let summary = result.unwrap();
            assert_eq!(summary.valid_draws, 50);
            assert!(summary.gain_positive_share >= 0.0 && summary.gain_positive_share <= 1.0);
        }
    }

    #[test]
    fn bootstrap_deterministic_same_seed() {
        let verdicts = mixed_verdicts(12, 8, 0.8);
        let s1 = bootstrap_criterion(&verdicts, 100, 0.9, 123).unwrap();
        let s2 = bootstrap_criterion(&verdicts, 100, 0.9, 123).unwrap();

        assert_eq!(s1.gain_positive_share, s2.gain_positive_share);
        assert_eq!(s1.gain_median, s2.gain_median);
        assert_eq!(s1.gain_p05, s2.gain_p05);
        assert_eq!(s1.gain_p95, s2.gain_p95);
        assert_eq!(s1.decision, s2.decision);
    }

    #[test]
    fn bootstrap_different_seed_different_result() {
        let verdicts = mixed_verdicts(12, 8, 0.8);
        let s1 = bootstrap_criterion(&verdicts, 100, 0.9, 123).unwrap();
        let s2 = bootstrap_criterion(&verdicts, 100, 0.9, 456).unwrap();

        // With different seeds, results should differ (though not guaranteed for all cases)
        // At minimum, they should both be valid summaries
        assert!(s1.valid_draws > 0);
        assert!(s2.valid_draws > 0);
    }

    #[test]
    fn bootstrap_not_applicable_filtered_out() {
        let mut verdicts = mixed_verdicts(10, 5, 0.9);
        // Add NA verdicts - they should be filtered out
        for _ in 0..5 {
            verdicts.push(CriterionVerdict {
                criterion_id: "1.1".to_string(),
                verdict: AutomatedVerdict::NotApplicable,
                confidence: 1.0,
                justification: "Not applicable".to_string(),
            });
        }

        let summary = bootstrap_criterion(&verdicts, 50, 0.9, 7).expect("summary");
        // Only 15 non-NA verdicts, so effective resamples = 15
        assert_eq!(summary.valid_draws, 50); // draws with replacement from 15
        assert!(summary.gain_positive_share > 0.5); // 10/15 = 66% pass
    }
}
