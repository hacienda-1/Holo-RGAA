"""Exécuter avec Python et openpyxl, sans compte Claude ni application externe."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from classeur_fictif import creer
from openpyxl import load_workbook

plugin = Path(__file__).resolve().parents[1]

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "test agences.xlsx"
    creer(path)
    initial = path.read_bytes()

    def run(*args, reject=False):
        before = path.read_bytes()
        proc = subprocess.run(
            [sys.executable, plugin / "skills/campagne/campagne.py", path, *args],
            check=False,
            capture_output=True,
            text=True,
        )
        if reject:
            assert proc.returncode and before == path.read_bytes(), proc
        else:
            assert not proc.returncode, proc.stderr
            return json.loads(proc.stdout)

    assert len(run("liste")) == 36
    assert len(run("preparer", "--lot", "1")) == 12
    assert not run(
        "preparer",
        "AG002",
        "--creneau",
        "lundi",
        "--creneau",
        "mardi",
        "--signature",
        "Test",
    )[0]["incomplet"]
    run("invitation", "AG002", reject=True)
    run("invitation", "AG002", "--date", "2025-01-06", "--confirmer")
    assert path.with_suffix(".xlsx.bak").read_bytes() == initial
    run("invitation", "AG002", "--confirmer", reject=True)
    run(
        "relance",
        "AG002",
        "--date",
        "2025-01-13",
        "--ferie",
        "2025-01-08",
        "--confirmer",
        reject=True,
    )
    run("relance", "AG002", "--date", "2025-01-14", "--confirmer")
    run("relance", "AG002", "--confirmer", reject=True)
    run("reponse", "AG002", "--confirmer")
    assert not run("preparer", "AG002", "--message", "relance")
    run("refus", "AG002", "--confirmer")
    assert not run("fiche", "AG002")[0]["actions"]
    rdv = ["--date", "2025-02-01", "--decideur", "--connaissait", "Oui", "--confirmer"]
    run("rdv", "AG001", "--volume", "4", *rdv, reject=True)
    for key in ["AG001", "AG003", "AG004", "AG005"]:
        run("rdv", key, "--volume", "5", *rdv)
    run("rdv", "AG006", "--volume", "5", *rdv, reject=True)
    run("rdv", "AG019", "--volume", "2", *rdv)
    run("entretien", "AG019", "--confirmer")
    assert run("bilan")["B"]["réalisés"] == 1
    book = load_workbook(path)
    assert book["Bilan"]["B2"].data_type == "f"
    assert book["Invitations"]["D2"].hyperlink
    book["Invitations"]["R7"] = book["Invitations"]["R3"].value
    book.save(path)
    run("preparer", "AG006", reject=True)
    book["Invitations"]["J1"] = "Colonne déplacée"
    book.save(path)
    run("refus", "AG001", "--confirmer", reject=True)
    print("OK — campagne simulée sur copie")
