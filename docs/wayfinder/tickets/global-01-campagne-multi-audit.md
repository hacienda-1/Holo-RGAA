# GLOBAL-01 — Campagne multi-audit, agrégation et gate de complétude

Labels : `wayfinder:task`, `priority:P0`

## Problème

Le batch exécute et persiste des audits par URL, mais il ne fournit pas encore un contrat complet de campagne : agrégation dédupliquée, pages exclues, échantillon, défauts communs, couverture par domaine et statut global non trompeur.

## Travail

Définir un résultat de campagne qui conserve les audits individuels et ajoute : couverture, erreurs, pages non testées, échantillonnage, critères transverses, regroupement des findings et état `complet/incomplet`. Le score RGAA ne doit jamais absorber les observations SEO, AEO, RGESN ou EAA.

## Critères d’acceptation

- une campagne possède un identifiant et une configuration versionnée ;
- chaque URL est `réussie`, `échouée`, `exclue`, `non testée` ou `terminée` ;
- la couverture est calculée sur le périmètre réellement exécuté ;
- un échantillon incomplet bloque toute déclaration de conformité ;
- les findings identiques peuvent être regroupés sans perdre les URLs sources ;
- les observations inter-domaines gardent compte, actif et provenance ;
- l’API, MCP et les rapports exposent le même statut de complétude ;
- tests de reprise, isolation organisationnelle et charge batch inclus.

## Dépendances

- #33, #42, #91, #1038
- #180, #183, #500

