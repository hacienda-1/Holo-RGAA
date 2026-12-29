"""Forme de la matrice clients (#1050) et de la signature des paquets.

Un test par critère d'acceptation documentaire : matrice versionnée, clients
validés ou explicitement en attente, ChatGPT séparé du contrat Claude,
paquet signé / versionné / haché, smoke test, personas.
"""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
DOC = (ROOT / "docs/distribution/matrice-clients.md").read_text(encoding="utf-8")
RELEASE = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
COLUMNS = ["Client", "OS", "Persona", "Plugin / paquet", "Transport", "Auth", "Preuve", "Statut"]
STATUTS = {"automatisé", "manuel", "non supporté"}


def rows():
    lines = [l for l in DOC.splitlines() if l.startswith("|")]
    header = [c.strip() for c in lines[0].strip("|").split("|")]
    return header, [dict(zip(header, (c.strip() for c in l.strip("|").split("|")))) for l in lines[2:]]


def row(client):
    return next(r for r in rows()[1] if r["Client"].startswith(client))


def section(title):
    match = re.search(rf"^#+ {re.escape(title)}\n(.*?)(?=^#+ |\Z)", DOC, re.M | re.S)
    assert match, f"section {title!r} absente"
    return match.group(1)


class MatriceClients(unittest.TestCase):
    def test_matrice_versionnee_avec_toutes_les_dimensions(self):
        self.assertRegex(DOC, r"Version de la matrice : \d+ — \d{4}-\d{2}-\d{2} — `rgaa-mcp` \d+\.\d+\.\d+")
        header, body = rows()
        self.assertEqual(header, COLUMNS)
        for r in body:
            self.assertIn(r["Statut"], STATUTS, r)
            self.assertTrue(all(r[c] for c in COLUMNS), r)

    def test_claude_desktop_par_mcpb_ou_configuration_locale(self):
        r = row("Claude Desktop")
        self.assertIn(".mcpb", r["Plugin / paquet"])
        self.assertIn("claude_desktop_config.json", r["Plugin / paquet"])
        self.assertEqual(r["Transport"], "stdio")
        self.assertIn("claude_desktop_config.json", section("Claude Desktop Chat"))

    def test_claude_code_par_plugin_skills_et_stdio(self):
        r = row("Claude Code")
        self.assertIn("plugin", r["Plugin / paquet"])
        self.assertIn("skills", r["Plugin / paquet"])
        self.assertEqual(r["Transport"], "stdio")
        self.assertIn("smoke_stdio", r["Preuve"])
        self.assertTrue((ROOT / "rgaa-rs/crates/rgaa-mcp/tests/smoke_stdio.rs").is_file())

    def test_codex_par_marketplace_ou_configuration(self):
        for client in ("Codex CLI", "Codex Desktop"):
            self.assertIn("config.toml", row(client)["Plugin / paquet"])
        self.assertIn("marketplace", row("Codex CLI")["Plugin / paquet"])
        self.assertIn("codex mcp list", section("Codex CLI et Codex Desktop"))

    def test_chatgpt_separe_du_contrat_claude(self):
        r = row("ChatGPT")
        self.assertNotIn("stdio", r["Transport"].replace("pas de stdio", ""))
        self.assertNotIn(".mcpb", r["Plugin / paquet"])
        self.assertEqual(r["Statut"], "non supporté")
        self.assertIn("help.openai.com", DOC)
        self.assertIn("#1056", section("ChatGPT"))

    def test_paquet_signe_versionne_et_verifie_par_hash(self):
        signing = section("Paquet signé, versionné, vérifié par hash")
        self.assertIn("sha256sum -c", signing)
        self.assertIn("gh attestation verify", signing)
        job = RELEASE.split("\n  package-mcpb:\n", 1)[1].split("\n  smoke-mcpb:\n", 1)[0]
        self.assertIn("id-token: write", job)
        self.assertIn("attestations: write", job)
        self.assertRegex(job, r"uses: actions/attest-build-provenance@v\d+\n\s+with:\n\s+subject-path: dist/mcpb/\*\.mcpb")
        self.assertIn("sha256sum \"$package\"", job)

    def test_smoke_installation_liste_audit_resultat_erreur_auth(self):
        smoke = (ROOT / "scripts/smoke-mcpb.py").read_text(encoding="utf-8")
        for step in ('"tools/list"', '"a11y.lint_static"', '"a11y.analyze"', "-32002"):
            self.assertIn(step, smoke)
        self.assertIn("scripts/smoke-mcpb.py", RELEASE)

    def test_personas_documentees(self):
        for persona in ("Agence", "Auditeur", "Développeur", "Client final"):
            self.assertGreater(len(section(persona).split()), 20, persona)
        cited = {p.strip() for r in rows()[1] for p in r["Persona"].split(",")}
        self.assertEqual(cited, {"agence", "auditeur", "développeur", "client final"})

    def test_chaque_client_manuel_a_sa_procedure(self):
        for r in rows()[1]:
            if r["Statut"] == "manuel":
                anchor = re.search(r"\(#([a-z0-9-]+)\)", r["Preuve"])
                self.assertTrue(anchor, r)
                heading = anchor.group(1).replace("-", " ")
                self.assertTrue(f"\n### {heading}\n" in DOC.lower(), r)


if __name__ == "__main__":
    unittest.main()
