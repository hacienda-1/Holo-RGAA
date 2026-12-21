# MCP-06 — Isoler compte/connecteurs et finaliser le registre généré

Labels : `wayfinder:task`, `area:mcp`, `priority:P2`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

Les opérations de comptes, d’actifs et de connecteurs sont sensibles et apparaissent dans la même surface que les lectures et audits. Les contrats sont également répartis entre MCP, HTTP, licences et tests.

## Travail

- isoler les outils compte/connecteurs dans un profil ou serveur authentifié ;
- exiger scopes et confirmation adaptés aux opérations d’écriture/révocation ;
- conserver la séparation organisationnelle ;
- publier le registre d’outils généré comme référence de documentation ;
- planifier la suppression des alias HTTP après la période de compatibilité.

## Critères d’acceptation

- le profil minimal ne voit aucun outil compte/connecteur ;
- une opération de révocation ou d’écriture est refusée sans scope adapté ;
- les tests prouvent l’isolation entre comptes ;
- la documentation générée correspond exactement au registre ;
- la date de fin de compatibilité des alias est documentée.

## Bloque

- MCP-02
- MCP-03

