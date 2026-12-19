"""Tester la négociation MCP et les onze outils sur une copie temporaire."""

import asyncio
import json
import tempfile
from email import policy
from email.parser import BytesParser
from pathlib import Path

from classeur_fictif import creer
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from openpyxl import Workbook, load_workbook

plugin = Path(__file__).resolve().parents[1]


async def test():
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "prospects.xlsx"
        creer(path)
        offre = Path(tmp) / "e-commerce.xlsx"
        book = Workbook()
        decision = book.active
        decision.title = "Décision"
        decision["B3"] = "E-commerce"
        decision["B4"] = "A"
        feuille = book.create_sheet("Entretiens")
        feuille.append(["Test"])
        feuille.append(
            [
                "Agence ID",
                "Entretien",
                "Profil",
                "Découvre Holo",
                "Événement passé",
                "Échéance future",
                "Budget identifié",
                "Prix accepté €",
                "Engagement",
                "Réf. justificatif",
                "Déclencheur ou refus",
                "Supplément accepté",
                "Spécifique",
                "Revente €",
                "Coût humain €",
                "Marge agence",
                "Action et date",
                "Groupe",
                "Validation",
                "Ferme",
                "Saisie finie",
                "Pièce vérifiée",
            ]
        )
        feuille["P3"] = "=1"
        book.save(offre)
        config = json.loads((plugin / ".mcp.json").read_text())["holo-prospection"]
        config["args"] = [
            arg.replace("${CLAUDE_PLUGIN_ROOT}", str(plugin)) for arg in config["args"]
        ]
        server = StdioServerParameters(
            **config,
            cwd=tmp,
            env={"HOLO_DECOUVERTE": str(offre), "HOLO_PROSPECTS": str(path)},
        )
        async with stdio_client(server) as streams, ClientSession(*streams) as client:
            await client.initialize()
            tools = (await client.list_tools()).tools
            assert len(tools) == 11
            assert {t.name for t in tools if not t.annotations.readOnlyHint} == {
                "ajouter_agence",
                "consigner",
                "enregistrer_rdv",
                "actualiser_contact",
                "calendrier",
                "brouillon",
                "reporter_entretien",
            }

            async def call(name, reject=False, **args):
                result = await client.call_tool(name, args)
                assert result.isError == reject, result.content[0].text
                return (
                    [json.loads(x.text) for x in result.content] if not reject else None
                )

            original = path.read_bytes()
            assert len(await call("liste", lot="1")) == 12
            assert (await call("fiche", agence="AG002"))[0]["id"] == "AG002"
            await call("fiche", True, agence="--help")
            assert len(await call("preparer", message="invitation", lot="1")) == 12
            draft = {
                "agence": "AG002",
                "message": "invitation",
                "creneaux": ["lundi", "mardi"],
                "signature": "Test",
            }
            await call("brouillon", **draft)
            mail = BytesParser(policy=policy.default).parsebytes(
                (Path(tmp) / "holo-AG002-invitation.eml").read_bytes()
            )
            assert (
                str(mail["To"]) == "agence2@example.invalid"
                and "lundi" in mail.get_content()
            )
            await call("brouillon", True, **draft)
            await call(
                "consigner",
                True,
                agence="AG002",
                evenement="invitation",
                confirme=False,
            )
            assert path.read_bytes() == original
            await call(
                "consigner",
                agence="AG002",
                evenement="invitation",
                confirme=True,
                jour="2025-01-06",
            )
            await call("consigner", agence="AG002", evenement="reponse", confirme=True)
            assert "relance" not in (await call("fiche", agence="AG002"))[0]["actions"]
            await call(
                "enregistrer_rdv",
                agence="AG002",
                jour="2025-02-05",
                volume=6,
                connaissait_holo=False,
                decideur_confirme=True,
                confirme=True,
            )
            assert (await call("bilan"))[0]["A"]["places"] == 1
            await call(
                "calendrier", True, agence="AG002", debut="2027-01-06T11:00:00+01:00"
            )
            await call("calendrier", agence="AG002", debut="2025-02-05T11:00:00+01:00")
            event = (Path(tmp) / "holo-AG002-2025-02-05.ics").read_text()
            assert (
                "DTSTART:20250205T100000Z" in event
                and "DTEND:20250205T104000Z" in event
            )
            await call(
                "actualiser_contact",
                True,
                agence="AG003",
                source="https://example.invalid/",
                email="agence2@example.invalid",
                confirme=True,
            )
            await call(
                "actualiser_contact",
                agence="AG003",
                source="https://example.invalid/",
                email="nouveau@example.invalid",
                confirme=True,
            )
            assert (await call("fiche", agence="AG003"))[0][
                "email"
            ] == "nouveau@example.invalid"
            bilan = {
                "agence": "AG002",
                "offre": "E-commerce",
                "constat": "=texte",
                "budget": False,
                "engagement": "Aucun",
                "confirme": True,
            }
            await call("reporter_entretien", True, **bilan)
            await call(
                "consigner", agence="AG002", evenement="entretien", confirme=True
            )
            await call("reporter_entretien", **bilan)
            await call("reporter_entretien", True, **bilan)
            feuille = load_workbook(offre)["Entretiens"]
            assert (
                feuille["D3"].value == "Oui"
                and feuille["K3"].data_type == "s"
                and feuille["P3"].data_type == "f"
            )
            assert len((await call("fiche", agence="AG002"))[0]["historique"]) == 4
            nouveau = {
                "agence": "AG037",
                "nom": "Agence exemple",
                "groupe": "A",
                "lot": "2",
                "source": "https://example.invalid/",
                "motif": "Maintenance",
                "objet": "Entretien",
                "invitation": "Bonjour [signature]",
                "relance": "Relance",
                "court": "Appel",
                "confirme": True,
            }
            await call("ajouter_agence", **nouveau)
            await call("ajouter_agence", True, **nouveau)
            assert (await call("fiche", agence="AG037"))[0]["statut"] == "À contacter"
            print("MCP stdio OK — 11 outils, aucun envoi")


asyncio.run(test())
