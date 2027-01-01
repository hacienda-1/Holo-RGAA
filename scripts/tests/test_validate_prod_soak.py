"""Tests the offline production soak evidence gate."""

from __future__ import annotations

import importlib.util
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("soak_gate", REPO / "scripts" / "validate-prod-soak.py")
soak_gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(soak_gate)


def complete_report() -> dict:
    return {
        "target_audits": 1_000,
        "concurrency": 8,
        "started": 1_000,
        "settled": 1_000,
        "audit_errors": 0,
        "peak_concurrency": 8,
        "cpu_count": 8,
        "obscura_workers": 8,
        "duration_seconds": 3_000,
        "peak_rss_mib": 3_000,
        "obscura_version": "0.2.4",
        "budget": {
            "max_duration_seconds": 3_600,
            "max_peak_rss_mib": 4_096,
            "decision_ref": "#39-decision",
            "decided_by": "owner",
        },
    }


class ProductionSoakGateTests(unittest.TestCase):
    def test_passes_only_complete_evidence_within_approved_budgets(self) -> None:
        self.assertEqual(soak_gate.evaluate(complete_report())[0], "passed")

    def test_missing_budgets_remain_needs_review(self) -> None:
        report = complete_report()
        report["budget"].update(max_duration_seconds=None, max_peak_rss_mib=None, decision_ref=None, decided_by=None)
        self.assertEqual(soak_gate.evaluate(report)[0], "needs_review")

    def test_incomplete_or_over_budget_run_cannot_pass(self) -> None:
        report = complete_report()
        report["settled"] = 999
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report["peak_rss_mib"] = 4_097
        self.assertEqual(soak_gate.evaluate(report)[0], "failed")

    def test_wrong_load_shape_is_non_evaluable(self) -> None:
        report = complete_report()
        report["concurrency"] = 7
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report["obscura_workers"] = 7
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")

    def test_known_incomplete_or_failed_run_is_not_masked_by_missing_budgets(self) -> None:
        report = complete_report()
        report["settled"] = 999
        report["budget"].update(max_duration_seconds=None, max_peak_rss_mib=None, decision_ref=None, decided_by=None)
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report["audit_errors"] = 1
        report["duration_seconds"] = None
        report["budget"].update(max_duration_seconds=None, max_peak_rss_mib=None, decision_ref=None, decided_by=None)
        self.assertEqual(soak_gate.evaluate(report)[0], "failed")

    def test_bridge_worker_floor_on_a_single_cpu(self) -> None:
        report = complete_report()
        report.update(cpu_count=1, obscura_workers=2)
        self.assertEqual(soak_gate.evaluate(report)[0], "passed")

    def test_non_finite_measurements_and_zero_capacity_are_non_evaluable(self) -> None:
        report = complete_report()
        report["duration_seconds"] = float("nan")
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report["budget"]["max_peak_rss_mib"] = float("inf")
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report["duration_seconds"] = 10**400
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report.update(cpu_count=0, obscura_workers=0)
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")
        report = complete_report()
        report.update(duration_seconds=0, peak_rss_mib=0)
        self.assertEqual(soak_gate.evaluate(report)[0], "non_evalue")


if __name__ == "__main__":
    unittest.main()
