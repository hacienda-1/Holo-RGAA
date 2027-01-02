# IMPL-EAA-13 — Inventorier les produits TIC utilisés pour fournir le service

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#1289](https://github.com/hacienda-1/Holo-RGAA/issues/1289)
- **Parent** : [Wayfinder EAA documents/produits #1276](https://github.com/hacienda-1/Holo-RGAA/issues/1276)
- **Spécification** : [documents et produits TIC](../eaa-documents-produits.md)
- **Dépend de** : IMPL-EAA-11 inventaire, #815 readiness, #817 dossier/gate, avis #811 pour les libellés juridiques

## Travail

Remplacer l’inventaire de démonstration seul par une collecte opérateur structurée de produits utilisés pour rendre le service : catégorie, fournisseur, modèle/version, rôle/fonctions, propriétaire, provenance et pièces. Relier les items à III(a) et rendre visibles les questions techniques à instruire au titre des exigences produits pertinentes.

## Acceptation

- L’inventaire distingue produit, service, document, contenu et inconnu; il relie chaque item aux fonctions/artefacts du service.
- Item sans preuve, version ou responsable bloque la complétude de l’exigence concernée et indique les champs/actions manquants.
- Le moteur ne déduit ni applicabilité, exemption ni conformité du produit; décisions explicites restent humaines.
- Les références de pièces sont hachées, vérifiées et archivées; les éléments hors moteur restent visibles dans le rapport.
- Un changement de version d’un produit demande une nouvelle revue; tests couvrent item absent, incomplet, version modifiée et produit non observable.

## Hors périmètre

Audit ou certification CE des produits, déclaration fabricant, collecte automatique d’informations fournisseur non publique.
