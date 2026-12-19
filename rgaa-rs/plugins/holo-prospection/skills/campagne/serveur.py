# /// script
# requires-python = ">=3.10"
# dependencies = ["mcp==1.30.0", "openpyxl==3.1.5"]
# ///
"""Outils locaux de campagne accessibles en MCP stdio."""

import os
from datetime import date
from pathlib import Path
from typing import Literal

from campagne import executer
from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

mcp = FastMCP("holo-prospection")
lecture = ToolAnnotations(readOnlyHint=True, openWorldHint=False)
ecriture = ToolAnnotations(
    readOnlyHint=False, destructiveHint=True, openWorldHint=False
)


def campagne(*argv):
    # Le chemin est choisi par le poste, jamais par le modèle.
    dossier = Path(os.getenv("CLAUDE_PROJECT_DIR") or Path.cwd())
    fichier = os.getenv("HOLO_PROSPECTS")
    if not fichier:
        candidats = [
            p
            for p in (
                dossier / "prospects.xlsx",
                dossier / "docs/wayfinder/decouverte-agences/prospects.xlsx",
            )
            if p.is_file()
        ]
        if len(candidats) != 1:
            raise ValueError(
                "Définir HOLO_PROSPECTS avec le chemin du classeur, puis redémarrer le serveur."
            )
        fichier = str(candidats[0])
    if Path(fichier).is_symlink():
        raise ValueError("Utiliser le chemin réel du classeur")
    return executer([fichier, *argv])


def jours(feries):
    return [f"--ferie={jour.isoformat()}" for jour in feries or []]


@mcp.tool(annotations=lecture)
def bilan():
    """Nombre de réservations et d’entretiens par groupe, avec le quota de personnes connaissant Holo."""
    return campagne("bilan")


@mcp.tool(annotations=lecture)
def liste(lot: Literal["1", "2"] | None = None, feries: list[date] | None = None):
    """Liste les agences, leurs statuts et actions possibles. Fournir les jours fériés locaux."""
    return campagne("liste", *([f"--lot={lot}"] if lot else []), *jours(feries))


@mcp.tool(annotations=lecture)
def fiche(agence: str, feries: list[date] | None = None):
    """Lit le contact, les sources et les messages d’une agence, par exemple AG002."""
    return campagne("fiche", identifiant(agence), *jours(feries))


def identifiant(valeur):
    if not (
        len(valeur) == 5
        and valeur.startswith("AG")
        and valeur[2:].isascii()
        and valeur[2:].isdigit()
    ):
        raise ValueError("Identifiant attendu au format AG001")
    return valeur


@mcp.tool(annotations=lecture)
def preparer(
    message: Literal["invitation", "relance"],
    agence: str | None = None,
    lot: Literal["1", "2"] | None = None,
    creneaux: list[str] | None = None,
    signature: str | None = None,
    feries: list[date] | None = None,
):
    """Produit des textes locaux sans envoi. Indiquer une agence ou un lot. Vérifier les réponses avant relance."""
    if bool(agence) == bool(lot):
        raise ValueError("Choisir une agence ou un lot")
    return campagne(
        "preparer",
        identifiant(agence) if agence else f"--lot={lot}",
        f"--message={message}",
        *[f"--creneau={c}" for c in creneaux or []],
        *([f"--signature={signature}"] if signature else []),
        *jours(feries),
    )


@mcp.tool(annotations=ecriture)
def consigner(
    agence: str,
    evenement: Literal[
        "invitation",
        "relance",
        "refus",
        "hors-cible",
        "entretien",
        "reponse",
        "annulation",
    ],
    confirme: bool,
    jour: date | None = None,
    feries: list[date] | None = None,
):
    """Enregistre un fait vérifié dans Excel avec sauvegarde. Jamais pour un brouillon. N’envoie rien."""
    return campagne(
        evenement,
        identifiant(agence),
        *([] if not confirme else ["--confirmer"]),
        *([f"--date={jour}"] if jour else []),
        *jours(feries),
    )


@mcp.tool(annotations=ecriture)
def enregistrer_rdv(
    agence: str,
    jour: date,
    volume: int,
    connaissait_holo: bool,
    decideur_confirme: bool,
    confirme: bool,
):
    """Consigne un rendez-vous accepté. Volume A = boutiques maintenues, B = réponses aux marchés en 12 mois. Aucun envoi."""
    return campagne(
        "rdv",
        identifiant(agence),
        f"--date={jour}",
        f"--volume={volume}",
        "--connaissait=Oui" if connaissait_holo else "--connaissait=Non",
        *(["--decideur"] if decideur_confirme else []),
        *(["--confirmer"] if confirme else []),
    )


if __name__ == "__main__":
    mcp.run(transport="stdio")
