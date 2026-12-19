# /// script
# requires-python = ">=3.10"
# dependencies = ["mcp==1.30.0", "openpyxl==3.1.5"]
# ///
"""Outils locaux de campagne accessibles en MCP stdio."""

import os
from datetime import date, datetime, timedelta, timezone
from email.headerregistry import Address
from email.message import EmailMessage
from email.policy import SMTP
from math import isfinite
from pathlib import Path
from typing import Literal
from urllib.parse import urlsplit
from uuid import uuid4

from campagne import charger, doublon, enregistrer, executer, journal, ouvrir
from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

mcp = FastMCP("holo-prospection")
lecture = ToolAnnotations(readOnlyHint=True, openWorldHint=False)
ecriture = ToolAnnotations(
    readOnlyHint=False, destructiveHint=True, openWorldHint=False
)


def classeur():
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
    return Path(fichier).resolve(strict=True)


def campagne(*argv):
    return executer([str(classeur()), *argv])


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


def adresse(valeur):
    if not valeur or not valeur.isascii() or any(c.isspace() for c in valeur):
        raise ValueError("Adresse professionnelle unique requise")
    contact = Address(addr_spec=valeur)
    if not contact.domain or not contact.username or contact.addr_spec != valeur:
        raise ValueError("Adresse professionnelle invalide")
    return contact


def exporter(nom, contenu):
    cible = classeur().parent / nom
    with cible.open("xb") as fichier:
        if os.name == "posix":
            os.fchmod(fichier.fileno(), 0o600)
        fichier.write(contenu)
    return {"fichier": str(cible), "envoye": False}


@mcp.tool(annotations=ecriture)
def brouillon(
    agence: str,
    message: Literal["invitation", "relance"],
    creneaux: list[str],
    signature: str,
    feries: list[date] | None = None,
):
    """Crée un .eml local sans envoi, sans modifier le statut ni écraser un brouillon existant."""
    if (
        not signature.strip()
        or len(creneaux) != (2 if message == "invitation" else 1)
        or not all(c.strip() for c in creneaux)
    ):
        raise ValueError("Signature et créneaux requis")
    messages = preparer(
        message, agence=agence, creneaux=creneaux, signature=signature, feries=feries
    )
    if not messages or messages[0]["incomplet"]:
        raise ValueError("Brouillon incomplet ou action indisponible")
    info = messages[0]
    if not info["objet"] or "[" in info["objet"]:
        raise ValueError("Objet à compléter")
    mail = EmailMessage(policy=SMTP)
    mail["X-Unsent"] = "1"
    mail["To"] = adresse(info["email"])
    mail["Subject"] = info["objet"]
    mail.set_content(info["texte"])
    return exporter(f"holo-{agence}-{message}.eml", mail.as_bytes())


@mcp.tool(annotations=ecriture)
def calendrier(agence: str, debut: datetime):
    """Exporte le rendez-vous déjà accepté en .ics local de 40 minutes, avec décalage UTC explicite."""
    info = fiche(agence)[0]
    jour = info["dates"][2]
    if isinstance(jour, datetime):
        jour = jour.date()
    if info["statut"] != "Réservé" or debut.utcoffset() is None or debut.date() != jour:
        raise ValueError("Vérifier la réservation, la date locale et le fuseau horaire")
    utc = debut.astimezone(timezone.utc)
    fin = utc + timedelta(minutes=40)
    lignes = [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//Holo//Prospection//FR",
        "BEGIN:VEVENT",
        f"UID:{uuid4()}@holo.invalid",
        f"DTSTAMP:{datetime.now(timezone.utc):%Y%m%dT%H%M%SZ}",
        f"DTSTART:{utc:%Y%m%dT%H%M%SZ}",
        f"DTEND:{fin:%Y%m%dT%H%M%SZ}",
        f"SUMMARY:Entretien Holo {agence}",
        "END:VEVENT",
        "END:VCALENDAR",
        "",
    ]
    return exporter(f"holo-{agence}-{jour}.ics", "\r\n".join(lignes).encode("ascii"))


def texte(cellule, valeur):
    if not valeur.strip() or len(valeur) > 32767:
        raise ValueError("Texte vide ou trop long")
    cellule.value = valeur
    cellule.data_type = "s"


def verifier_source(source, confirme):
    url = urlsplit(source)
    if (
        not confirme
        or url.scheme != "https"
        or not url.hostname
        or url.username is not None
        or any(c.isspace() for c in source)
    ):
        raise ValueError("Confirmation et source HTTPS publique requises")


@mcp.tool(annotations=ecriture)
def ajouter_agence(
    agence: str,
    nom: str,
    groupe: Literal["A", "B"],
    lot: Literal["1", "2"],
    source: str,
    motif: str,
    objet: str,
    invitation: str,
    relance: str,
    court: str,
    confirme: bool,
    email: str | None = None,
):
    """Ajoute une agence et ses modèles de message à une place libre. N’effectue aucune prise de contact."""
    verifier_source(source, confirme)
    identifiant(agence)
    path, initial, book, rows, messages = ouvrir(classeur())
    if agence in rows or agence in messages:
        raise ValueError("Identifiant déjà utilisé")
    if email is not None:
        adresse(email)
    contacts = book["Invitations"]
    for n in range(2, 62):
        r = contacts[n]
        if all(c.value is None and not c.hyperlink for c in r if c.column != 14):
            break
    else:
        raise ValueError("Aucune place disponible dans le modèle de 60 lignes")
    for col, val in [
        (0, agence),
        (1, groupe),
        (2, nom),
        (3, "Source"),
        (9, "À contacter"),
        (14, motif),
    ]:
        texte(r[col], val)
    r[3].hyperlink = source
    if email:
        texte(r[17], email)
        r[19].hyperlink = source
    if doublon(r, rows):
        raise ValueError("Agence ou adresse déjà présente")
    feuille = book["Messages"]
    m = next(
        (
            ligne
            for ligne in feuille.iter_rows(min_row=2, max_row=61, max_col=10)
            if all(c.value is None and not c.hyperlink for c in ligne)
        ),
        None,
    )
    if m is None:
        raise ValueError("Feuille Messages complète")
    for c, v in zip(
        m,
        [
            lot,
            groupe,
            nom,
            agence,
            email or "À vérifier",
            objet,
            invitation,
            relance,
            "Référence",
            court,
        ],
    ):
        texte(c, v)
    m[8].hyperlink = source
    journal(book, agence, "ajout", date.today(), "À contacter")
    enregistrer(book, path, initial)
    return {"id": agence, "ligne": n}


@mcp.tool(annotations=ecriture)
def actualiser_contact(
    agence: str,
    source: str,
    confirme: bool,
    email: str | None = None,
    telephone: str | None = None,
    interlocuteur: str | None = None,
    fonction: str | None = None,
):
    """Actualise des coordonnées professionnelles vérifiées avec leur source HTTPS, après confirmation."""
    verifier_source(source, confirme)
    path, initial, book, rows, messages = ouvrir(classeur())
    r = rows[identifiant(agence)]
    if r[9].value in ("Refus", "Hors cible") or not any(
        (email, telephone, interlocuteur, fonction)
    ):
        raise ValueError("Contact exclu ou modification vide")
    m = messages[agence]
    if email is not None:
        adresse(email)
        texte(m[4], email)
        m[4].hyperlink = source
    if telephone is not None and not (email or r[17].value):
        texte(m[4], "Téléphone · " + telephone)
        m[4].hyperlink = source
    for index, valeur in (
        (15, interlocuteur),
        (16, fonction),
        (17, email),
        (18, telephone),
    ):
        if valeur is not None:
            texte(r[index], valeur)
            r[20 if index < 17 else 19].hyperlink = source
    if doublon(r, rows):
        raise ValueError("Doublon de coordonnées")
    journal(book, agence, "contact", date.today(), r[9].value)
    enregistrer(book, path, initial)
    return {"id": agence, "source": source}


@mcp.tool(annotations=ecriture)
def reporter_entretien(
    agence: str,
    offre: str,
    constat: str,
    budget: bool,
    engagement: Literal["Aucun", "Lettre", "Pilote", "Commande", "Abonnement"],
    confirme: bool,
    prix: float | None = None,
    reference: str | None = None,
    piece_verifiee: bool = False,
    evenement: date | None = None,
    echeance: date | None = None,
    supplement: bool | None = None,
    specifique: bool | None = None,
    revente: float | None = None,
    cout_humain: float | None = None,
    suite: str | None = None,
):
    """Reporte un entretien réalisé dans la copie privée HOLO_DECOUVERTE. Ne remplace jamais une réponse."""
    fichier = os.getenv("HOLO_DECOUVERTE")
    if (
        not confirme
        or not fichier
        or Path(fichier).is_symlink()
        or Path(fichier).name.lower() == "decouverte.xlsx"
    ):
        raise ValueError(
            "Confirmer et configurer HOLO_DECOUVERTE sur une copie renommée"
        )
    info = fiche(agence)[0]
    if (
        info["statut"] != "Réalisé"
        or info["connaissait"] not in ("Oui", "Non")
        or not isinstance(info["dates"][2], date)
    ):
        raise ValueError("Entretien réalisé et profil qualifié requis")
    path, initial, book = charger(Path(fichier))
    decision = book["Décision"]
    if decision["B3"].value != offre or decision["B4"].value != info["groupe"]:
        raise ValueError("Offre ou groupe différent du classeur")
    if any(
        v is not None and (not isfinite(v) or v < 0)
        for v in (prix, revente, cout_humain)
    ):
        raise ValueError("Montant invalide")
    if piece_verifiee and not reference:
        raise ValueError("Référence de la pièce requise")
    feuille = book["Entretiens"]
    colonnes = "Agence ID|Entretien|Profil|Découvre Holo|Événement passé|Échéance future|Budget identifié|Prix accepté €|Engagement|Réf. justificatif|Déclencheur ou refus|Supplément accepté|Spécifique|Revente €|Coût humain €|Marge agence|Action et date|Groupe|Validation|Ferme|Saisie finie|Pièce vérifiée"
    if [c.value for c in feuille[2][:22]] != colonnes.split("|"):
        raise ValueError("Colonnes du modèle d’entretien modifiées")
    lignes = list(feuille.iter_rows(min_row=3, max_row=14, max_col=22))
    if any(r[0].value == agence for r in lignes):
        raise ValueError("Entretien déjà saisi")

    def oui(v):
        return None if v is None else ("Oui" if v else "Non")

    valeurs = [
        agence,
        info["dates"][2],
        "Oui",
        oui(info["connaissait"] == "Non"),
        evenement,
        echeance,
        oui(budget),
        prix,
        engagement,
        reference,
        constat,
        oui(supplement),
        oui(specifique),
        revente,
        cout_humain,
        None,
        suite,
        None,
        None,
        None,
        None,
        oui(piece_verifiee),
    ]
    for ligne in lignes:
        if any(c.value is not None for c in (*ligne[:15], ligne[16], ligne[21])):
            continue
        for c, v in zip(ligne, valeurs):
            if isinstance(v, str):
                texte(c, v)
            elif v is not None:
                c.value = v
        enregistrer(book, path, initial)
        return {"agence": agence, "ligne": ligne[0].row, "offre": offre}
    raise ValueError("Aucune ligne vide sur les douze prévues")


if __name__ == "__main__":
    mcp.run(transport="stdio")
