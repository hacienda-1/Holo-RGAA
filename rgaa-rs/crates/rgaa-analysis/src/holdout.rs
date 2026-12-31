//! Chronological holdout validation for deterministic probes (P-00, spec §8).
//!
//! This module validates that a deterministic probe's predictions on historical
//! pages beat a flat baseline. It is the deletion test: if removed, bad probes
//! silently pass.
//!
//! **Requires ground-truth labels** — only works for criteria with historical
//! manual audit data (axe-core violations → manual audit labels). Integration
//! with `rgaa-orchestrator::pipeline::assemble_page_audit` is marked TODO
//! pending a label store.

use crate::error::{analysis_error, Result};
use rgaa_core::types::PageResult;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Baseline predictor type for holdout comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Baseline {
    /// Flat average of the training labels.
    #[default]
    FlatAverage,
}

/// Configuration for holdout validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldoutConfig {
    /// Fraction of chronological data used for training (default 0.75).
    #[serde(default = "default_train_fraction")]
    pub train_fraction: f64,
    /// Baseline predictor to compare against (default FlatAverage).
    #[serde(default)]
    pub baseline: Baseline,
    /// Minimum pages required in test split to run validation (default 10).
    #[serde(default = "default_min_pages")]
    pub min_pages: usize,
}

impl Default for HoldoutConfig {
    fn default() -> Self {
        Self {
            train_fraction: default_train_fraction(),
            baseline: Baseline::FlatAverage,
            min_pages: default_min_pages(),
        }
    }
}

fn default_train_fraction() -> f64 {
    0.75
}

fn default_min_pages() -> usize {
    10
}

/// Outcome of probe validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeValidation {
    /// Probe MAE < baseline MAE on held-out test pages.
    Passes,
    /// Probe MAE >= baseline MAE, or not enough data.
    Fails,
    /// Fewer than `min_pages` in test split; validation skipped.
    InsufficientData,
}

/// A single page's probe result paired with its ground-truth label.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabeledPageResult {
    /// The page result containing the probe's prediction for a criterion.
    pub page: PageResult,
    /// Ground-truth label from manual audit for the probe's criterion.
    /// `true` = violation exists (Fail), `false` = no violation (Pass).
    pub ground_truth: bool,
    /// The criterion ID this probe evaluates.
    pub criterion_id: String,
    /// The probe mechanism ID (e.g., "probe-11-6-x").
    pub probe_id: String,
}

/// Mean Absolute Error between predictions and ground truth.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mae {
    pub value: f64,
    pub sample_count: usize,
}

impl Mae {
    fn new(value: f64, sample_count: usize) -> Self {
        Self { value, sample_count }
    }
}

/// Validates a deterministic probe using chronological holdout.
///
/// # Arguments
/// * `probe_id` - The probe mechanism ID (e.g., "probe-11-6-x")
/// * `labeled_pages` - Chronologically ordered pages with probe predictions and ground-truth labels
/// * `config` - Holdout configuration
///
/// # Returns
/// * `ProbeValidation::Passes` if probe MAE < baseline MAE on test split
/// * `ProbeValidation::Fails` if probe MAE >= baseline MAE
/// * `ProbeValidation::InsufficientData` if test split has fewer than `min_pages`
///
/// # Errors
/// Returns error if `labeled_pages` is empty, `train_fraction` not in (0,1),
/// or probe predictions cannot be extracted from page results.
pub fn validate_probe(
    probe_id: &str,
    labeled_pages: &[LabeledPageResult],
    config: &HoldoutConfig,
) -> Result<ProbeValidation> {
    if labeled_pages.is_empty() {
        return Err(analysis_error(
            "holdout",
            "no labeled pages provided for probe validation",
        ));
    }

    if !(0.0..1.0).contains(&config.train_fraction) {
        return Err(analysis_error(
            "holdout",
            format!("train_fraction must be in (0,1), got {}", config.train_fraction),
        ));
    }

    // Filter pages for this specific probe
    let probe_pages: Vec<_> = labeled_pages
        .iter()
        .filter(|p| p.probe_id == probe_id)
        .collect();

    if probe_pages.is_empty() {
        return Err(analysis_error(
            "holdout",
            format!("no pages found for probe {}", probe_id),
        ));
    }

    // Chronological split at train_fraction
    let split_idx = (probe_pages.len() as f64 * config.train_fraction).floor() as usize;
    let split_idx = split_idx.clamp(1, probe_pages.len().saturating_sub(1));

    let train = &probe_pages[..split_idx];
    let test = &probe_pages[split_idx..];

    if test.len() < config.min_pages {
        return Ok(ProbeValidation::InsufficientData);
    }

    // Extract predictions and ground truth
    let (train_preds, train_labels): (Vec<f64>, Vec<bool>) = train
        .iter()
        .filter_map(|p| extract_probe_prediction(&p.page, &p.criterion_id, probe_id).map(|pred| (pred, p.ground_truth)))
        .unzip();

    let (test_preds, test_labels): (Vec<f64>, Vec<bool>) = test
        .iter()
        .filter_map(|p| extract_probe_prediction(&p.page, &p.criterion_id, probe_id).map(|pred| (pred, p.ground_truth)))
        .unzip();

    if train_preds.is_empty() || test_preds.is_empty() {
        return Ok(ProbeValidation::InsufficientData);
    }

    // Fit baseline on training labels (flat average)
    let baseline_value = train_labels.iter().filter(|&&l| l).count() as f64 / train_labels.len() as f64;

    // Compute MAE on test set
    let probe_mae = compute_mae(&test_preds, &test_labels);
    let baseline_mae = compute_mae_baseline(&test_labels, baseline_value);

    // Probe passes only if it beats the flat baseline
    if probe_mae.value.is_nan() || probe_mae.value >= baseline_mae.value {
        Ok(ProbeValidation::Fails)
    } else {
        Ok(ProbeValidation::Passes)
    }
}

/// Extracts a probe's binary prediction (0.0 or 1.0) from a page's criterion result.
///
/// Looks for the criterion result matching `criterion_id` with source containing
/// the `probe_id`, and returns 1.0 for Fail, 0.0 for Pass/NotApplicable.
fn extract_probe_prediction(
    page: &PageResult,
    criterion_id: &str,
    probe_id: &str,
) -> Option<f64> {
    page.criteria
        .iter()
        .find(|c| c.criterion_id == criterion_id && c.source.contains(probe_id))
        .map(|c| match c.status {
            rgaa_core::types::CriterionStatus::Fail => 1.0,
            rgaa_core::types::CriterionStatus::Pass => 0.0,
            rgaa_core::types::CriterionStatus::NotApplicable => 0.0,
            _ => 0.0, // NeedsReview, NotTested → treat as no violation predicted
        })
}

/// Computes Mean Absolute Error between continuous predictions and binary labels.
fn compute_mae(predictions: &[f64], labels: &[bool]) -> Mae {
    debug_assert_eq!(predictions.len(), labels.len());
    let n = predictions.len();
    if n == 0 {
        return Mae::new(f64::NAN, 0);
    }
    let sum_abs_error: f64 = predictions
        .iter()
        .zip(labels.iter())
        .map(|(pred, &label)| (pred - label as u8 as f64).abs())
        .sum();
    Mae::new(sum_abs_error / n as f64, n)
}

/// Computes MAE of a constant baseline predictor against binary labels.
fn compute_mae_baseline(labels: &[bool], baseline_value: f64) -> Mae {
    let n = labels.len();
    if n == 0 {
        return Mae::new(f64::NAN, 0);
    }
    let sum_abs_error: f64 = labels
        .iter()
        .map(|&label| (baseline_value - label as u8 as f64).abs())
        .sum();
    Mae::new(sum_abs_error / n as f64, n)
}

/// Aggregated validation results for multiple probes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldoutReport {
    pub probe_validations: HashMap<String, ProbeValidation>,
    pub config: HoldoutConfig,
    pub total_pages: usize,
    pub train_pages: usize,
    pub test_pages: usize,
}

/// Runs holdout validation for all probes that have labeled data.
///
/// # TODO
/// Integrate with `rgaa-orchestrator::pipeline::assemble_page_audit` after probe
/// results are merged. Requires a label store (axe-core violations → manual audit
/// labels) to populate `LabeledPageResult::ground_truth`.
pub fn validate_all_probes(
    labeled_pages: &[LabeledPageResult],
    config: &HoldoutConfig,
) -> Result<HoldoutReport> {
    if labeled_pages.is_empty() {
        return Err(analysis_error(
            "holdout",
            "no labeled pages provided for probe validation",
        ));
    }

    // Group by probe_id
    let mut by_probe: HashMap<String, Vec<&LabeledPageResult>> = HashMap::new();
    for page in labeled_pages {
        by_probe.entry(page.probe_id.clone()).or_default().push(page);
    }

    let mut probe_validations = HashMap::new();
    for (probe_id, pages) in by_probe {
        // Convert Vec<&LabeledPageResult> to &[LabeledPageResult] by collecting owned values
        let owned_pages: Vec<LabeledPageResult> = pages.into_iter().cloned().collect();
        let validation = validate_probe(&probe_id, &owned_pages, config)?;
        probe_validations.insert(probe_id, validation);
    }

    let total_pages = labeled_pages.len();
    let train_pages = (total_pages as f64 * config.train_fraction).floor() as usize;
    let test_pages = total_pages - train_pages;

    Ok(HoldoutReport {
        probe_validations,
        config: config.clone(),
        total_pages,
        train_pages,
        test_pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::types::{PageResult, CriterionResult, CriterionStatus, Classification, AutomatedVerdict, VerdictBasis};


    fn make_page_result(criterion_id: &str, probe_id: &str, status: CriterionStatus) -> PageResult {
        let criterion = CriterionResult {
            criterion_id: criterion_id.to_string(),
            title: "Test".into(),
            classification: Classification::Deterministe,
            status,
            violations: vec![],
            raw_confidence: None,
            confidence: None,
            justification: None,
            source: probe_id.to_string(),
            citations: vec![],
            considered_sources: vec![],
            tests: vec![],
            automated_verdict: Some(AutomatedVerdict::Fail),
            verdict_basis: vec![VerdictBasis::Deterministic],
            evidence: vec![],
            confidence_calibration_version: None,
            review_required: false,
            review_reason: None,
            verified_status: None,
            review_events: vec![],
        };
        PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: vec![criterion],
            compliance_rate: 0.0,
            crawl_depth: 0,
        }
    }

    fn make_labeled_page(
        criterion_id: &str,
        probe_id: &str,
        predicted_status: CriterionStatus,
        ground_truth: bool,
    ) -> LabeledPageResult {
        LabeledPageResult {
            page: make_page_result(criterion_id, probe_id, predicted_status),
            ground_truth,
            criterion_id: criterion_id.to_string(),
            probe_id: probe_id.to_string(),
        }
    }

    #[test]
    fn probe_beats_baseline_passes() {
        // 40 pages: probe predicts perfectly, baseline is 0.5
        // With 75% train: 30 train, 10 test (meets min_pages=10)
        let mut pages = Vec::new();
        for i in 0..40 {
            let ground_truth = i % 2 == 0;
            pages.push(make_labeled_page(
                "11.6",
                "probe-11-6-x",
                if ground_truth { CriterionStatus::Fail } else { CriterionStatus::Pass },
                ground_truth,
            ));
        }

        let config = HoldoutConfig::default();
        let result = validate_probe("probe-11-6-x", &pages, &config).unwrap();
        assert_eq!(result, ProbeValidation::Passes);
    }

    #[test]
    fn probe_worse_than_baseline_fails() {
        // Probe always predicts Pass (0.0), ground truth is 50% Fail
        // Baseline = 0.5, Probe MAE = 0.5, Baseline MAE = 0.5 → probe MAE >= baseline MAE → Fails
        // 40 pages: 30 train, 10 test (meets min_pages=10)
        let mut pages = Vec::new();
        for i in 0..40 {
            let ground_truth = i % 2 == 0;
            pages.push(make_labeled_page(
                "11.6",
                "probe-11-6-x",
                CriterionStatus::Pass, // Always predicts Pass
                ground_truth,
            ));
        }

        let config = HoldoutConfig::default();
        let result = validate_probe("probe-11-6-x", &pages, &config).unwrap();
        assert_eq!(result, ProbeValidation::Fails);
    }

    #[test]
    fn insufficient_data_returns_insufficient() {
        // Only 5 pages, min_pages = 10, test split = 1 page
        let mut pages = Vec::new();
        for _ in 0..5 {
            pages.push(make_labeled_page(
                "11.6",
                "probe-11-6-x",
                CriterionStatus::Pass,
                false,
            ));
        }

        let config = HoldoutConfig::default();
        let result = validate_probe("probe-11-6-x", &pages, &config).unwrap();
        assert_eq!(result, ProbeValidation::InsufficientData);
    }

    #[test]
    fn empty_pages_errors() {
        let config = HoldoutConfig::default();
        let result = validate_probe("probe-11-6-x", &[], &config);
        assert!(result.is_err());
    }

    #[test]
    fn invalid_train_fraction_errors() {
        let config = HoldoutConfig { train_fraction: 1.5, ..Default::default() };
        let pages = vec![make_labeled_page("11.6", "probe-11-6-x", CriterionStatus::Pass, false)];
        let result = validate_probe("probe-11-6-x", &pages, &config);
        assert!(result.is_err());
    }

    #[test]
    fn probe_not_found_errors() {
        let config = HoldoutConfig::default();
        let pages = vec![make_labeled_page("11.6", "probe-other", CriterionStatus::Pass, false)];
        let result = validate_probe("probe-11-6-x", &pages, &config);
        assert!(result.is_err());
    }

    #[test]
    fn validate_all_probes_groups_correctly() {
        let mut pages = Vec::new();
        // 20 pages for probe A (perfect) -> 15 train, 5 test
        for i in 0..20 {
            let gt = i % 2 == 0;
            pages.push(make_labeled_page("11.6", "probe-a", if gt { CriterionStatus::Fail } else { CriterionStatus::Pass }, gt));
        }
        // 20 pages for probe B (always predicts Pass, ground truth always Fail) -> clearly fails
        for _ in 0..20 {
            pages.push(make_labeled_page("11.6", "probe-b", CriterionStatus::Pass, true));
        }

        let config = HoldoutConfig { min_pages: 2, ..Default::default() };
        let report = validate_all_probes(&pages, &config).unwrap();

        assert_eq!(report.probe_validations.get("probe-a"), Some(&ProbeValidation::Passes));
        assert_eq!(report.probe_validations.get("probe-b"), Some(&ProbeValidation::Fails));
    }
}