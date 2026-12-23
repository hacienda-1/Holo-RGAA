# GLOBAL-02 — Contrat de provenance et de couverture inter-domaines

Labels : `wayfinder:task`, `priority:P1`

## Problème

Les domaines RGAA, SEO/AEO/GEO, RGESN, EAA, performance et contenu existent, mais leurs observations ne partagent pas encore un contrat unique de provenance, de version, d’état incomplet et de rattachement à un actif.

## Travail

Définir un contrat transversal pour chaque observation : domaine, référentiel/version, organisation, compte, actif, URL, campagne, source, horodatage, preuve, statut, niveau de confiance et motif d’incomplétude.

## Critères d’acceptation

- aucune observation ne peut être rattachée à un autre compte ;
- chaque observation indique sa version de référentiel ;
- absence de preuve et non-applicabilité sont distinctes ;
- les rapports conservent les observations séparées par domaine ;
- les exports JSON/HTML/PDF/SARIF gardent l’identifiant de preuve ;
- les connecteurs externes indiquent consentement, portée et identifiant externe ;
- tests de mélange de comptes et de reprise après redémarrage inclus.

## Dépendances

- #996, #1003
- #626, #942
- #171, #811
- #1038

