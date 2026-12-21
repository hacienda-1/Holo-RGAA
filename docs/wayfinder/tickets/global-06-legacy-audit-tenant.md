# GLOBAL-06 — Wiring legacy `/audit` et frontière tenant

Labels : `wayfinder:task`, `priority:P0`

## Problème

La route legacy `/audit` est déclarée séparément des routes modernes. La documentation historique signale une protection incomplète ; il faut une preuve de wiring en déploiement, pas seulement des fonctions d’autorisation isolées.

## Critères d’acceptation

- test HTTP sans authentification sur `/audit` refusé en configuration hosted ;
- test d’identité étrangère refusé ;
- org/compte persistés et contrôlés sur le chemin legacy ;
- SQLite local est explicitement mono-user ;
- PostgreSQL applique le filtre tenant sur toutes les lectures/écritures concernées ;
- les erreurs ne révèlent pas l’existence d’un audit étranger.

## Dépendances

#1003, #1041, #1043.

