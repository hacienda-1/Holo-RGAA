# /// script
# requires-python = ">=3.10"
# dependencies = ["openpyxl==3.1.5"]
# ///
"""Suivi local du classeur Holo. Aucun appel réseau ou envoi."""

import argparse
import json
import os
import tempfile
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

from openpyxl import load_workbook

ACTIONS = {
    "invitation": "Invitée",
    "relance": "Relancée",
    "refus": "Refus",
    "hors-cible": "Hors cible",
    "rdv": "Réservé",
    "entretien": "Réalisé",
    "reponse": "Réponse reçue",
    "annulation": "Annulé",
}


def echeance(jour, feries):
    if isinstance(jour, datetime):
        jour = jour.date()
    if not isinstance(jour, date):
        raise TypeError("Date d’invitation absente ou invalide")
    restant = 5
    while restant:
        jour += timedelta(days=1)
        if jour.weekday() < 5 and jour not in feries:
            restant -= 1
    return jour


def index(sheet, col, entetes):
    for lettre, nom in entetes.items():
        if sheet[f"{lettre}1"].value != nom:
            raise ValueError(f"{sheet.title} : colonne {lettre} attendue « {nom} »")
    result = {}
    for row in list(sheet.rows)[1:]:
        key = row[col].value
        if key is None:
            continue
        if (
            not isinstance(key, str)
            or not (
                key.startswith("AG")
                and len(key) == 5
                and key[2:].isascii()
                and key[2:].isdigit()
            )
            or key in result
        ):
            raise ValueError(
                f"Identifiant invalide ou en double dans {sheet.title} : {key}"
            )
        result[key] = row
    return result


def quotas(rows, groupe):
    actifs = [
        r for r in rows if r[1].value == groupe and r[9].value in ("Réservé", "Réalisé")
    ]
    return {
        "places": len(actifs),
        "connues": sum(r[8].value != "Non" for r in actifs),
        "réalisés": sum(r[9].value == "Réalisé" for r in actifs),
    }


def options(r, today, feries):
    statut = r[9].value
    if statut in ("Refus", "Hors cible", "Réalisé"):
        return []
    if statut == "Réservé":
        return ["entretien", "annulation", "refus"]
    if statut not in ("À contacter", "Invitée", "Relancée", "Réponse reçue", "Annulé"):
        raise ValueError(f"Statut inconnu : {statut}")
    choix = ["refus", "hors-cible", "rdv"]
    if statut in ("Invitée", "Relancée"):
        choix.append("reponse")
    if statut == "À contacter" and not r[10].value and not r[11].value:
        choix.append("invitation")
    if (
        statut == "Invitée"
        and not r[11].value
        and echeance(r[10].value, feries) <= today
    ):
        choix.append("relance")
    return choix


def doublon(row, rows):
    for other in rows.values():
        if other is row:
            continue
        for index_col in (2, 17):
            value = row[index_col].value
            if (
                value
                and str(other[index_col].value).strip().casefold()
                == str(value).strip().casefold()
            ):
                return True
    return False


def enregistrer(book, path, initial):
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        out = Path(tmp) / path.name
        book.save(out)
        load_workbook(out, read_only=True).close()
        if path.read_bytes() != initial:
            raise ValueError(
                "Classeur modifié en parallèle, relire avant de poursuivre"
            )
        backup = path.with_suffix(".xlsx.bak")
        previous = Path(tmp) / backup.name
        previous.touch(mode=0o600)
        previous.write_bytes(initial)
        os.replace(previous, backup)
        out.chmod(path.stat().st_mode & 0o777)
        os.replace(out, path)


def charger(path):
    path = path.resolve(strict=True)
    if path.suffix.lower() != ".xlsx":
        raise ValueError("Classeur .xlsx requis")
    if path.name.startswith("~$") or path.with_name("~$" + path.name).exists():
        raise ValueError("Classeur ouvert dans Excel, le fermer avant de poursuivre")
    initial = path.read_bytes()
    book = load_workbook(path)
    return path, initial, book


def ouvrir(path):
    path, initial, book = charger(path)
    rows = index(
        book["Invitations"],
        0,
        {
            "A": "ID agence",
            "B": "Groupe",
            "C": "Agence",
            "G": "Volume A ou B",
            "H": "Décideur confirmé",
            "I": "Connaissait Holo",
            "J": "Statut",
            "K": "Invitation",
            "L": "Relance",
            "M": "Entretien",
            "R": "E-mail professionnel",
            "S": "Téléphone public",
            "T": "Source contact",
            "U": "Source fonction",
            "P": "Interlocuteur potentiel",
            "Q": "Fonction publiée ou à demander",
            "O": "Note / suite",
            "D": "Source publique",
        },
    )
    messages = index(
        book["Messages"],
        3,
        {
            "A": "Lot",
            "B": "Groupe",
            "C": "Agence",
            "D": "ID",
            "E": "Canal proposé",
            "F": "Objet",
            "G": "Invitation à copier",
            "H": "Relance unique · J+5 ouvrés",
            "J": "Appel ou formulaire · version courte",
        },
    )
    for key, r in rows.items():
        if r[1].value not in ("A", "B") or not r[2].value:
            raise ValueError(f"Groupe ou agence manquant pour {key}")
        if key not in messages:
            raise ValueError(f"Ligne Messages absente pour {key}")
        m = messages[key]
        if (m[1].value, m[2].value) != (r[1].value, r[2].value):
            raise ValueError(f"Agence ou groupe incohérent pour {key}")
    return path, initial, book, rows, messages


def journal(book, agence, action, jour, statut):
    if "Journal Holo" not in book.sheetnames:
        book.create_sheet("Journal Holo").append(
            ["Agence", "Action", "Date", "Statut", "Saisie UTC"]
        )
    feuille = book["Journal Holo"]
    if [c.value for c in feuille[1]] != [
        "Agence",
        "Action",
        "Date",
        "Statut",
        "Saisie UTC",
    ]:
        raise ValueError("Structure du journal inattendue")
    feuille.append(
        [
            agence,
            action,
            jour,
            statut,
            datetime.now(timezone.utc).isoformat(timespec="seconds"),
        ]
    )


def executer(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("classeur", type=Path)
    parser.add_argument(
        "action", choices=["bilan", "liste", "fiche", "preparer", *ACTIONS]
    )
    parser.add_argument("id", nargs="?")
    parser.add_argument("--lot", choices=["1", "2"])
    parser.add_argument("--ferie", action="append", type=date.fromisoformat, default=[])
    parser.add_argument(
        "--message", choices=["invitation", "relance"], default="invitation"
    )
    parser.add_argument("--creneau", action="append", default=[])
    parser.add_argument("--signature")
    parser.add_argument("--date", type=date.fromisoformat)
    parser.add_argument("--volume", type=int)
    parser.add_argument("--connaissait", choices=["Oui", "Non"])
    parser.add_argument("--decideur", action="store_true")
    parser.add_argument("--confirmer", action="store_true")
    args = parser.parse_args(argv)
    path, initial, book, rows, messages = ouvrir(args.classeur)
    today = date.today()
    if args.action == "fiche" and not args.id:
        raise ValueError("Identifiant requis")
    if args.action == "bilan":
        return {g: quotas(rows.values(), g) for g in "AB"}
    if args.action == "preparer" and bool(args.lot) == bool(args.id):
        raise ValueError("Choisir une agence ou un lot")
    if args.action in ("liste", "fiche", "preparer"):
        result = []
        for key, r in rows.items():
            if args.id and key != args.id:
                continue
            m = messages[key]
            if args.lot and not str(m[0].value).startswith(args.lot):
                continue
            item = {
                "id": key,
                "agence": r[2].value,
                "groupe": r[1].value,
                "lot": m[0].value,
                "statut": r[9].value,
                "actions": options(r, today, args.ferie),
            }
            if "relance" in item["actions"] or r[9].value == "Invitée":
                item["relance_possible_le"] = echeance(r[10].value, args.ferie)
            if args.action == "preparer":
                if args.message not in item["actions"]:
                    continue
                if doublon(r, rows):
                    raise ValueError(
                        f"Doublon potentiel pour {key}, vérifier avant contact"
                    )
                texte = m[6 if args.message == "invitation" else 7].value
                if not isinstance(texte, str) or not texte.strip():
                    raise ValueError(f"Message à compléter pour {key}")
                champs = (
                    ["[créneau 1]", "[créneau 2]"]
                    if args.message == "invitation"
                    else ["[nouveau créneau]"]
                )
                for champ, valeur in zip(champs, args.creneau):
                    texte = texte.replace(champ, valeur)
                if args.signature:
                    texte = texte.replace("[signature]", args.signature)
                item.update(
                    email=r[17].value,
                    canal=m[4].value,
                    objet=m[5].value,
                    texte=texte,
                    incomplet="[" in texte,
                )
            if args.action == "fiche":
                if "Journal Holo" in book.sheetnames:
                    item["historique"] = [
                        list(row[1:])
                        for row in book["Journal Holo"].values
                        if row[0] == key
                    ]
                item.update(
                    connaissait=r[8].value,
                    contact=r[15].value,
                    role=r[16].value,
                    email=r[17].value,
                    telephone=r[18].value,
                    invitation=m[6].value,
                    objet=m[5].value,
                    relance=m[7].value,
                    court=m[9].value,
                    note=r[14].value,
                    dates=[c.value for c in r[10:13]],
                    sources=[
                        c.hyperlink.target for c in (r[3], r[19], r[20]) if c.hyperlink
                    ],
                )
            result.append(item)
        if args.id and args.id not in rows:
            raise ValueError("Identifiant introuvable")
        return result
    if not args.confirmer or args.id not in rows:
        raise ValueError(
            "Identifiant et --confirmer requis pour consigner un fait vérifié"
        )
    r = rows[args.id]
    jour = args.date or today
    if args.action != "rdv" and jour > today:
        raise ValueError("Un fait accompli ne peut pas être daté dans le futur")
    if args.action not in options(r, jour, args.ferie):
        raise ValueError("Transition interdite ou prématurée")
    if args.action in ("invitation", "relance", "rdv") and doublon(r, rows):
        raise ValueError(
            "Agence ou adresse partagée, rapprocher les lignes avant contact"
        )
    if args.action in ("invitation", "relance"):
        r[10 if args.action == "invitation" else 11].value = jour
    if args.action == "rdv":
        g = r[1].value
        if (
            not args.date
            or not args.decideur
            or not args.connaissait
            or (args.volume or 0) < {"A": 5, "B": 2}[g]
        ):
            raise ValueError(
                "Date, décideur, connaissance préalable et volume éligible requis"
            )
        q = quotas(rows.values(), g)
        if q["places"] >= 12 or (args.connaissait == "Oui" and q["connues"] >= 4):
            raise ValueError("Quota du groupe atteint")
        r[6].value, r[7].value, r[8].value, r[12].value = (
            args.volume,
            "Oui",
            args.connaissait,
            jour,
        )
    if args.action == "entretien":
        r[12].value = jour
    r[9].value = ACTIONS[args.action]
    journal(book, args.id, args.action, jour, r[9].value)
    enregistrer(book, path, initial)
    return {"id": args.id, "statut": r[9].value, "sauvegarde": str(path) + ".bak"}


if __name__ == "__main__":
    try:
        print(json.dumps(executer(), ensure_ascii=False, default=str))
    except (TypeError, ValueError, KeyError, OSError) as exc:
        raise SystemExit(str(exc))
