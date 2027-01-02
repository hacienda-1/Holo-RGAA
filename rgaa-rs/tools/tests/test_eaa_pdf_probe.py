import importlib.util
import io
import json
import shutil
import tempfile
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).parents[1] / "eaa_pdf_probe.py"
SPEC = importlib.util.spec_from_file_location("eaa_pdf_probe", MODULE_PATH)
probe = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(probe)

CORPUS = Path(__file__).parents[2] / "crates/rgaa-test-corpus/eaa-ecommerce"
POPPLER_AVAILABLE = shutil.which("pdfinfo") is not None and shutil.which("pdftotext") is not None


@unittest.skipUnless(POPPLER_AVAILABLE, "local Poppler tools are required for PDF fixture inspection")
class EaaPdfProbeFixtures(unittest.TestCase):
    def test_tagged_untagged_and_image_only_pdfs_are_distinguished(self):
        expected = {
            "invoice-tagged.pdf": (True, True),
            "invoice-untagged.pdf": (False, True),
            "invoice-scanned.pdf": (False, False),
        }
        for name, (tagged, extractable_text) in expected.items():
            with self.subTest(name=name):
                result = probe.inspect_pdf(CORPUS / name)
                self.assertIs(result["tagged_metadata"], tagged)
                self.assertIs(result["extractable_text_observed"], extractable_text)
                self.assertEqual(result["page_count"], 1)
                self.assertEqual(len(result["document_sha256"]), 64)

    def test_output_contains_hashes_and_observations_but_no_document_text_or_verdict(self):
        result = probe.inspect_pdf(CORPUS / "invoice-tagged.pdf")
        serialized = json.dumps(result, ensure_ascii=False).lower()
        self.assertNotIn("invoice sample", serialized)
        self.assertNotIn("conforme", serialized)
        self.assertEqual(result["network_access"], "none; input is read from a local file and only local Poppler processes run")
        self.assertTrue(result["reading_order_evidence"].startswith("SHA-256"))

    def test_repeated_inspection_of_same_fixture_is_deterministic(self):
        pdf = CORPUS / "invoice-tagged.pdf"
        self.assertEqual(probe.inspect_pdf(pdf), probe.inspect_pdf(pdf))


class EaaPdfProbeLimits(unittest.TestCase):
    def test_hashing_stops_at_the_pdf_size_limit(self):
        with self.assertRaisesRegex(probe.ProbeError, "size limit"):
            probe._digest_file(io.BytesIO(b"12345"), 4)

    def test_pdf_language_hex_strings_are_decoded(self):
        with tempfile.NamedTemporaryFile() as pdf:
            pdf.write(b"/Lang <656e2d5553>")
            pdf.flush()
            self.assertEqual(probe._pdf_declared_language(Path(pdf.name)), (True, "en-US"))
            pdf.seek(0)
            pdf.truncate()
            pdf.write(b"/Lang <FEFF0065006E002D00550053>")
            pdf.flush()
            self.assertEqual(probe._pdf_declared_language(Path(pdf.name)), (True, "en-US"))
            pdf.seek(0)
            pdf.truncate()
            pdf.write(b"/Lang < 656e 2d 5553 >")
            pdf.flush()
            self.assertEqual(probe._pdf_declared_language(Path(pdf.name)), (True, "en-US"))
            pdf.seek(0)
            pdf.truncate()
            pdf.write(b"/Lang <656e6>")
            pdf.flush()
            self.assertEqual(probe._pdf_declared_language(Path(pdf.name)), (True, "en`"))

    def test_oversized_input_is_rejected_before_starting_poppler(self):
        with tempfile.NamedTemporaryFile() as oversized:
            oversized.truncate(probe.MAX_PDF_BYTES + 1)
            with self.assertRaisesRegex(probe.ProbeError, "size"):
                probe.inspect_pdf(Path(oversized.name))

    def test_missing_local_tool_fails_closed_without_network_fallback(self):
        with self.assertRaisesRegex(probe.ProbeError, "unavailable"):
            probe.inspect_pdf(CORPUS / "invoice-tagged.pdf", pdfinfo="no-such-pdfinfo-tool")

    def test_invalid_pdf_fails_closed_without_a_verdict(self):
        with self.assertRaises(probe.ProbeError):
            probe.inspect_pdf(CORPUS / "invoice-invalid.pdf")

    def test_unsupported_format_fails_closed_without_a_verdict(self):
        with self.assertRaises(probe.ProbeError):
            probe.inspect_pdf(CORPUS / "invoice-unsupported.html")

    def test_local_crawler_manifest_links_downloaded_bytes_to_page_evidence_without_fetching(self):
        manifest = {
            "version": 1,
            "artifacts": [
                {
                    "source_url": "https://shop.example.invalid/public/terms.pdf?rev=1",
                    "artifact_path": "invoice-tagged.pdf",
                    "source_page_evidence": "sha256:" + "a" * 64 + ":terms.html",
                }
            ],
        }
        with tempfile.TemporaryDirectory() as temporary_directory:
            manifest_path = Path(temporary_directory) / "manifest.json"
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            result = probe.inspect_manifest(manifest_path, CORPUS)

        row = result["observations"][0]
        self.assertEqual(len(row["source_url_sha256"]), 64)
        self.assertEqual(row["source_page_evidence"], manifest["artifacts"][0]["source_page_evidence"])
        self.assertNotIn("source_url", row)
        self.assertIn("never fetched", result["network_access"])

    def test_local_manifest_rejects_path_escape_and_non_http_urls(self):
        base_entry = {
            "source_url": "https://shop.example.invalid/terms.pdf",
            "artifact_path": "../invoice.pdf",
            "source_page_evidence": "sha256:" + "b" * 64 + ":page.html",
        }
        with tempfile.TemporaryDirectory() as temporary_directory:
            manifest_path = Path(temporary_directory) / "manifest.json"
            manifest = {"version": 1, "artifacts": [base_entry.copy()]}
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(probe.ProbeError, "stay below"):
                probe.inspect_manifest(manifest_path, CORPUS)

            manifest["artifacts"][0]["artifact_path"] = "invoice-tagged.pdf"
            manifest["artifacts"][0]["source_url"] = "file:///etc/passwd"
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(probe.ProbeError, r"HTTP\(S\)"):
                probe.inspect_manifest(manifest_path, CORPUS)


if __name__ == "__main__":
    unittest.main()
