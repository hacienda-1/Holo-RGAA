# IMPL-EAA-12 — Couvrir les documents numériques non-web

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#1288](https://github.com/hacienda-1/Holo-RGAA/issues/1288)
- **Parent** : [Wayfinder EAA documents/produits #1276](https://github.com/hacienda-1/Holo-RGAA/issues/1276)
- **Spécification** : [documents et produits TIC](../eaa-documents-produits.md)
- **Dépend de** : #816 parcours, #817 dossier/gate, IMPL-EAA-11 inventaire, #818 corpus

## Travail

Étendre le flux EAA qui observe déjà les PDF publics liés aux pages échantillonnées. Rattacher chaque document aux artefacts, exigences et contrôles concernés; couvrir les documents fournis dans un parcours et déclarer explicitement les formats non pris en charge. Réutiliser la sonde PDF locale, ses limites de capture et ses observations-only. Toute acquisition réseau passe par les gardes de `rgaa-spider`.

## Acceptation

- Les fixtures balisé, non balisé, scanné, invalide et type non pris en charge produisent des états explicites et déterministes.
- L’échec de téléchargement/sonde ou format inconnu reste à revoir; aucune absence de signal ne devient absence de défaut.
- Chaque observation a la provenance source/page/document/probe et les preuves hachées correspondantes.
- Les octets téléchargés, compte d’artefacts et temps de sonde sont bornés; les documents privés exigent mandat.
- Le ZIP valide et inclut chaque preuve; une preuve absente/altérée bloque l’archive.
- Tests d’intégration utilisent des fixtures locales et n’exigent aucun réseau externe.

## Hors périmètre

Audit exhaustif de PDF/UA ou de tous les formats bureautiques, verdict légal, achat/soumission en ligne.
