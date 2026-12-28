"""Tests de la porte de publication du catalogue d'agences (issue #738).

Lancement : python3 -m unittest discover -s scripts/tests -p 'test_check_agency_catalogue.py' -v
"""

from __future__ import annotations

import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("gate", REPO / "scripts" / "check-agency-catalogue.py")
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)

SKILL = "agency-plugins/agence-exemple/skills/synthese-agence"


def summary(status: str = "passed", exit_code: int = 0, path: str = SKILL) -> dict:
    return {"total": 1, "skills": [{"path": path, "overall_status": status, "exit_code": exit_code}]}


class AgencyGateTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        shutil.copytree(REPO / "agency-plugins", self.tmp / "agency-plugins")
        self.reports = self.tmp / "reports"
        self.reports.mkdir()

    def write_summary(self, document: dict) -> None:
        (self.reports / "summary.json").write_text(json.dumps(document), encoding="utf-8")

    def run_gate(self) -> int:
        return gate.main(["--tier1", str(self.reports)], repo=self.tmp)

    def test_depot_publiable_quand_tier1_vert(self) -> None:
        self.write_summary(summary(path=f"/workspace/{SKILL}"))
        self.assertEqual(self.run_gate(), 0)

    def test_refus_si_tier1_rouge(self) -> None:
        self.write_summary(summary(status="failed", exit_code=1))
        self.assertEqual(self.run_gate(), 1)

    def test_refus_si_skill_absente_du_rapport(self) -> None:
        self.write_summary(summary(path="ailleurs/skills/x"))
        self.assertEqual(self.run_gate(), 1)

    def test_refus_sans_rapport_tier1(self) -> None:
        self.assertEqual(self.run_gate(), 1)

    def test_refus_si_tier1_inacheve(self) -> None:
        self.write_summary({**summary(), "error": "scan interrompu"})
        self.assertEqual(self.run_gate(), 1)

    def test_refus_si_manifeste_et_catalogue_divergent(self) -> None:
        catalogue = self.tmp / gate.CATALOGUE
        document = json.loads(catalogue.read_text(encoding="utf-8"))
        document["plugins"][0]["version"] = "9.9.9"
        catalogue.write_text(json.dumps(document), encoding="utf-8")
        self.write_summary(summary())
        self.assertEqual(self.run_gate(), 1)

    def test_refus_si_sidecar_hors_contrat(self) -> None:
        sidecar = self.tmp / "agency-plugins/agence-exemple/sidecars/titre-page/sidecar.toml"
        sidecar.write_text('id = "titre-page"\nversion = "0.1.0"\n', encoding="utf-8")
        self.assertEqual(gate.main(["--paths"], repo=self.tmp), 1)

    def test_paths_liste_les_racines_de_skills(self) -> None:
        entries = gate.load_catalogue(REPO)
        self.assertIn("agency-plugins/agence-exemple", [entry["chemin"] for entry in entries])


if __name__ == "__main__":
    unittest.main()
