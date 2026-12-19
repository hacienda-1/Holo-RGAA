"""Campagne locale reproductible sans aucune donnée de prospection."""

from pathlib import Path

from openpyxl import load_workbook

KIT = Path(__file__).resolve().parents[4] / "docs/wayfinder/decouverte-agences"


def creer(path):
    book = load_workbook(KIT / "recrutement.xlsx")
    contacts = book["Invitations"]
    messages = book["Messages"]
    assert all(
        c.value is None
        for row in contacts.iter_rows(min_row=2)
        for c in row
        if c.column != 14
    )
    assert all(c.value is None for row in messages.iter_rows(min_row=2) for c in row)
    for n in range(36):
        ident = f"AG{n + 1:03}"
        groupe = "A" if n < 18 else "B"
        agence = f"Agence fictive {n + 1}"
        email = f"agence{n + 1}@example.invalid"
        for col, value in enumerate([ident, groupe, agence, "Source"], 1):
            contacts.cell(n + 2, col, value)
        contacts[f"J{n + 2}"] = "À contacter"
        contacts[f"D{n + 2}"].hyperlink = "https://example.invalid/"
        contacts[f"R{n + 2}"] = email
        for col, value in enumerate(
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
            ],
            1,
        ):
            messages.cell(n + 2, col, value)
    book.save(path)
