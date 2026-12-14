import json
import importlib.util
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).parents[1] / "eaa_service_info_probe.py"
SPEC = importlib.util.spec_from_file_location("eaa_service_info_probe", MODULE_PATH)
probe = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(probe)
inspect_snapshot = probe.inspect_snapshot

FIXTURES = (
    Path(__file__).parents[2]
    / "crates/rgaa-test-corpus/eaa-ecommerce/information"
)
EXPECTED = json.loads((FIXTURES / "expected-controls-v1.json").read_text(encoding="utf-8"))


class EaaServiceInfoProbe(unittest.TestCase):
    def test_hidden_aria_content_and_void_elements_do_not_hide_following_content(self):
        result = probe.inspect_snapshot_bytes(
            b'<section aria-hidden="true">customer support</section>'
            b'<aside aria-hidden>customer support</aside>'
            b'<img aria-hidden="true"><p>customer support</p>',
            "fixture.html",
        )
        self.assertEqual(
            result["topics"]["support_service"]["candidate_state"], "candidate_found"
        )
        self.assertEqual(
            result["topics"]["support_service"]["matched_signal_ids"],
            ["support_service:phrase:1"],
        )

    def test_nested_hidden_elements_remain_suppressed_after_inner_close(self):
        result = probe.inspect_snapshot_bytes(
            b'<div hidden>customer <div>support</div> customer support</div>',
            "fixture.html",
        )
        self.assertEqual(
            result["topics"]["support_service"]["candidate_state"],
            "no_candidate_found_in_snapshot",
        )

    def test_present_information_is_returned_as_candidates_with_hashed_source(self):
        case = EXPECTED["cases"][0]
        result = inspect_snapshot(FIXTURES / case["artifact"])
        found = {
            topic
            for topic, observation in result["topics"].items()
            if observation["candidate_state"] == "candidate_found"
        }
        self.assertEqual(found, set(case["expected_candidates"]))
        self.assertEqual(result["contact_channel_candidates"], case["expected_channels"])
        self.assertTrue(all(item["requires_human_review"] for item in result["topics"].values()))
        self.assertEqual(len(result["source_snapshot_sha256"]), 64)

    def test_contact_links_alone_do_not_count_as_accessibility_or_compatibility_information(self):
        case = EXPECTED["cases"][1]
        result = inspect_snapshot(FIXTURES / case["artifact"])
        found = {
            topic
            for topic, observation in result["topics"].items()
            if observation["candidate_state"] == "candidate_found"
        }
        self.assertEqual(found, set(case["expected_candidates"]))
        self.assertEqual(result["contact_channel_candidates"], case["expected_channels"])
        self.assertTrue(result["contact_is_not_accessibility_evidence"])
        self.assertEqual(EXPECTED["claims"]["legal_applicability"], "not_assessed")
        self.assertEqual(EXPECTED["claims"]["conformity"], "not_assessed")

    def test_hidden_content_is_ignored_and_same_snapshot_is_deterministic(self):
        snapshot = FIXTURES / "support-contact-only.html"
        first = inspect_snapshot(snapshot)
        second = inspect_snapshot(snapshot)
        self.assertEqual(first, second)
        serialized = json.dumps(first, ensure_ascii=False).lower()
        self.assertNotIn("compatible with assistive technologies", serialized)
        self.assertIn("no legal or accessibility verdict", result_text(first))

    def test_assisted_candidate_recall_meets_fixture_threshold_without_false_positives(self):
        """Measure fixture phrase recall only, not F-EAA-10 profile recall."""
        true_positive = false_negative = false_positive = 0
        for case in EXPECTED["cases"]:
            expected = set(case["expected_candidates"])
            result = inspect_snapshot(FIXTURES / case["artifact"])
            found = {
                topic
                for topic, observation in result["topics"].items()
                if observation["candidate_state"] == "candidate_found"
            }
            true_positive += len(expected & found)
            false_negative += len(expected - found)
            false_positive += len(found - expected)

        recall = true_positive / (true_positive + false_negative)
        self.assertGreaterEqual(recall, 0.70)
        self.assertEqual(false_positive, 0)


def result_text(result):
    return result["interpretation"].lower()


if __name__ == "__main__":
    unittest.main()
