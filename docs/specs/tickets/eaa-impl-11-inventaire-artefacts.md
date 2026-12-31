# IMPL-EAA-11 — Inventaire typé des artefacts et traçabilité EAA

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#1287](https://github.com/hacienda-1/Holo-RGAA/issues/1287)
- **Parent** : [Wayfinder EAA documents/produits #1276](https://github.com/hacienda-1/Holo-RGAA/issues/1276)
- **Spécification** : [documents et produits TIC](../eaa-documents-produits.md)
- **Dépend de** : modèle EAA existant (#814), readiness (#815), dossier/gate (#817)

## Travail

Introduire un modèle runtime versionné d’inventaire des artefacts observés ou déclarés pour un service : kind, identifiant, provenance, contexte, propriétaire, date/version, liens aux exigences/contrôles et preuves hachées. Adapter l’inventaire produit du corpus au même format. Conserver la séparation catalogue (`rgaa-core`), collecte (`rgaa-obscura`), assemblage (`rgaa-orchestrator`) et rendu/gate (`rgaa-report`).

## Acceptation

- Les types sont sérialisables et versionnés; les chemins locaux et octets ne sont pas exposés dans le dossier.
- Kind, état de collecte et état d’applicabilité sont indépendants; un artefact inconnu/incomplet reste `RequiresReview`.
- Validation rejette IDs dupliqués, références d’exigence inconnues, source vide et référence d’évidence mal formée.
- `product-inventory.json` passe par le modèle partagé au lieu d’être consommé uniquement comme JSON ad hoc de fixture.
- Tests couvrent compatibilité des données existantes, fixtures, erreurs et déterminisme.

## Hors périmètre

La conclusion d’applicabilité ou de conformité d’un produit, l’audit mobile natif, et les nouveaux parseurs de documents.
