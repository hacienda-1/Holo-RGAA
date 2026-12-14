"""Reproducible metrics for the local EAA service-information fixtures."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).parents[1]
FIXTURES = ROOT / "crates/rgaa-test-corpus/eaa-ecommerce/information"
ANNOTATIONS = FIXTURES / "expected-controls-v1.json"
PROBE_PATH = Path(__file__).with_name("eaa_service_info_probe.py")


def _load_probe():
    spec = importlib.util.spec_from_file_location("eaa_service_info_probe", PROBE_PATH)
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load local service-information probe")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def measure() -> dict[str, object]:
    """Measure fixture-level candidate recall and false positives."""
    annotations = json.loads(ANNOTATIONS.read_text(encoding="utf-8"))
    probe = _load_probe()
    true_positive = false_negative = false_positive = true_negative = 0
    cases = []
    for case in annotations["cases"]:
        result = probe.inspect_snapshot(FIXTURES / case["artifact"])
        found = {
            topic for topic, observation in result["topics"].items()
            if observation["candidate_state"] == "candidate_found"
        }
        expected = set(case["expected_candidates"])
        expected_absent = set(case.get("expected_absent_candidates", ()))
        true_positive += len(found & expected)
        false_negative += len(expected - found)
        false_positive += len(found & expected_absent)
        true_negative += len(expected_absent - found)
        cases.append({
            "id": case["id"],
            "artifact": case["artifact"],
            "expected_candidates": sorted(expected),
            "observed_candidates": sorted(found),
            "expected_absent_candidates": sorted(expected_absent),
            "source_snapshot_sha256": result["source_snapshot_sha256"],
        })

    return {
        "dataset_id": annotations["dataset_id"],
        "dataset_version": annotations["version"],
        "metric_scope": "annotated local HTML fixture topics; phrase candidates only",
        "profile_recall_claim": False,
        "counts": {
            "true_positive": true_positive,
            "false_negative": false_negative,
            "false_positive": false_positive,
            "true_negative": true_negative,
        },
        "fixture_recall": true_positive / (true_positive + false_negative),
        "fixture_false_positive_count": false_positive,
        "cases": cases,
        "interpretation": "synthetic fixture metric only; no profile-wide recall or legal/accessibility verdict",
    }


if __name__ == "__main__":
    print(json.dumps(measure(), ensure_ascii=False, sort_keys=True, separators=(",", ":")))
