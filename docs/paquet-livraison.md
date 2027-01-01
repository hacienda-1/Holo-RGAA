# Paquet de livraison téléchargeable (#565)

`rgaa export paquet --input bundle.json --pack pack.json --dossier sortie/ --service … --organisme …`
écrit, depuis un seul bundle d'audit :

| Fichier | Contenu |
|---|---|
| `rapport.html`, `rapport.json` | rapport détaillé (HTML sans script, marque blanche si `--marque`) et source structurée |
| `methode.md` | méthode, outils, versions et usage de l'IA |
| `export-pack.json` | échantillon, contact de retour, dérogations, contenus non soumis |
| `declaration.html` | seulement si `gates_declaration_rgaa` et `validate_export` l'autorisent |
| `checklist-publication.md` | cases à cocher par le responsable, destinations, vérification après dépôt |
| `index.json` | identifiant du dossier, référentiel, horodatage, empreinte des sources, SHA-256 de chaque fichier, critères non vérifiés, motif de refus de la déclaration |

Le rapport PDF/UA natif peut être inclus en activant la feature Cargo `pdf-native`
de `rgaa-cli`. Le rendu valide la structure PDF/UA avant de livrer `rapport.pdf`;
son empreinte figure dans l'index et la checklist. La compilation par défaut reste sans PDF natif.

L'état est toujours `a_publier`. Le logiciel ne publie rien, ne marque jamais « publié »
et ne délivre pas de certification. Un audit incomplet donne un paquet sans déclaration,
avec le motif du refus ; un critère sans décision vérifiée est listé dans `non_verifies`.

Pas encore fournis : `grille.csv` (la grille Ara se génère depuis un `AuditResult`,
`rgaa export grille`) et publication automatisée.
