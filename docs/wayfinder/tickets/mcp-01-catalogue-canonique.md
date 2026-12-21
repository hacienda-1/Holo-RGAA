# MCP-01 — Catalogue canonique et surface production minimale

Labels : `wayfinder:task`, `area:mcp`, `priority:P0`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

`ToolServer::tool_names()` expose les noms namespacés et environ 23 alias historiques. `explore` est ajouté en mode développeur. Cette duplication augmente la surface de découverte sans ajouter de capacité.

## Travail

- conserver les noms namespacés comme noms canoniques MCP ;
- retirer les alias de `tools/list` ;
- conserver temporairement le dispatch HTTP des alias avec une réponse de dépréciation ;
- ne jamais exposer `explore` dans la liste production ;
- documenter la période de compatibilité des alias.

## Critères d’acceptation

- `tools/list` production ne contient aucun alias historique ;
- `explore` n’apparaît qu’avec la feature dev ;
- les alias HTTP existants continuent de fonctionner pendant la compatibilité ;
- les tests de contrat et de transport sont mis à jour ;
- aucun outil canonique ne change de comportement.

## Bloque

Aucun.

