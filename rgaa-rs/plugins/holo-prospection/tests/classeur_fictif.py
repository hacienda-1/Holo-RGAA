"""Campagne locale reproductible sans aucune donnée de prospection."""

from openpyxl import Workbook


def creer(path):
    book = Workbook()
    bilan = book.active
    bilan.title = "Bilan"
    bilan["B2"] = '=COUNTIF(Invitations!J2:J37,"Réservé")'
    contacts = book.create_sheet("Invitations")
    contacts.append(
        [
            "ID agence",
            "Groupe",
            "Agence",
            "Source publique",
            "Effectif",
            "Rôle visé",
            "Volume A ou B",
            "Décideur confirmé",
            "Connaissait Holo",
            "Statut",
            "Invitation",
            "Relance",
            "Entretien",
            "Profil",
            "Note / suite",
            "Interlocuteur potentiel",
            "Fonction publiée ou à demander",
            "E-mail professionnel",
            "Téléphone public",
            "Source contact",
            "Source fonction",
            "Identification",
        ]
    )
    messages = book.create_sheet("Messages")
    messages.append(
        [
            "Lot",
            "Groupe",
            "Agence",
            "ID",
            "Canal proposé",
            "Objet",
            "Invitation à copier",
            "Relance unique · J+5 ouvrés",
            "Source du motif",
            "Appel ou formulaire · version courte",
        ]
    )
    for n in range(36):
        ident = f"AG{n + 1:03}"
        groupe = "A" if n < 18 else "B"
        agence = f"Agence fictive {n + 1}"
        email = f"agence{n + 1}@example.invalid"
        contacts.append(
            [
                ident,
                groupe,
                agence,
                "Source",
                None,
                None,
                None,
                None,
                None,
                "À contacter",
            ]
        )
        contacts[f"D{n + 2}"].hyperlink = "https://example.invalid/"
        contacts[f"R{n + 2}"] = email
        messages.append(
            [
                "1 · Départ" if n % 18 < 6 else "2 · Réserve",
                groupe,
                agence,
                ident,
                email,
                "Entretien",
                "[créneau 1] ou [créneau 2] ? [signature]",
                "[nouveau créneau] ? [signature]",
                None,
                "Demande de contact",
            ]
        )
    book.save(path)
