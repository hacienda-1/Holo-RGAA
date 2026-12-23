# GLOBAL-09 — RLS, rétention, quotas et observabilité plateforme

Labels : `wayfinder:task`, `priority:P2`

## Problème

La plateforme possède des limites de crawl, de batch et de stockage, mais la frontière RLS, la rétention, les quotas, les métriques de queue/lease et les alertes disque ne forment pas encore un contrat opérationnel unique.

## Critères d’acceptation

- décision explicite sur RLS ou alternative équivalente ;
- rétention et purge des audits/batches/export documentées ;
- quotas par organisation et coût par URL observables ;
- métriques queue, lease, retry, failed URL et durée par phase ;
- alertes disque/cache avant saturation ;
- procédure Basemind reconstructible sans supprimer les sources ;
- aucun score ou résultat perdu silencieusement après redémarrage.

## Dépendances

#380, #824, #1003, #1044.

