# GLOBAL-03 — Garde-fous Basemind, caches et espace disque

Labels : `wayfinder:task`, `priority:P2`

## Problème

Basemind a subi une corruption/indisponibilité d’index liée à Fjall et à la saturation disque. Le workspace a été réparé, mais le volume reste à environ 96 % et les caches Cargo/Basemind peuvent de nouveau bloquer GC, builds ou scans.

## Travail

- documenter les seuils d’alerte disque ;
- rendre la GC Basemind observable et vérifiable ;
- distinguer caches supprimables et caches nécessaires aux builds ;
- fournir une commande de diagnostic non destructive ;
- vérifier le comportement quand le disque ne permet plus une écriture temporaire ;
- générer régulièrement CODEMAP si le fichier est attendu par les agents.

## Critères d’acceptation

- alerte avant saturation critique ;
- aucune commande de maintenance ne cible le workspace source par défaut ;
- la récupération d’un index corrompu est documentée ;
- la GC échoue explicitement sans masquer l’état ;
- la procédure conserve les caches Cargo utiles ;
- test ou smoke check de l’état `indexing=false` après reconstruction.

## Dépendances

Aucune dépendance produit. À traiter avant les campagnes de charge importantes.

