# GLOBAL-04 — Autorisation connecteurs et comptes par identité

Labels : `wayfinder:task`, `priority:P0`

## Problème

La recherche MCP a identifié un bypass potentiel sur cinq opérations connecteur en mode identités. Les opérations sensibles ne doivent pas être protégées uniquement par la découverte ou par un filtrage de liste.

## Critères d’acceptation

- chaque action connecteur résout identité, organisation et compte avant dispatch ;
- absence d’accord, scope ou compte correspondants = refus par défaut ;
- tests négatifs pour identité étrangère, compte absent, révocation et token expiré ;
- aucune donnée de connecteur étranger n’apparaît dans une liste ou une erreur ;
- les chemins stdio et HTTP ont la même politique d’autorisation ;
- les opérations `compte.*` ne restent pas `Exempt` sans décision produit explicite.

## Dépendances

#1034, #1036, #1041, #1045, #1003.

