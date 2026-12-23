# MCP-04 — Workflow MCP multi-audit

Labels : `wayfinder:task`, `area:mcp`, `priority:P1`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

Le multi-audit existe dans l’orchestrateur et l’API, mais l’agent ne dispose pas d’un workflow MCP explicite. Il risque d’orchestrer des appels URL par URL et de perdre la vision de campagne.

## Travail

Exposer un workflow borné :

- `audit.batch_run` ;
- `audit.batch_status` ;
- `audit.batch_result` ;
- `audit.batch_compare` uniquement si les données historiques nécessaires sont déjà disponibles.

Le workflow doit conserver les résultats par URL, les erreurs, les pages non testées, la couverture et l’état de complétude.

## Critères d’acceptation

- un batch retourne un identifiant stable ;
- son état est récupérable après redémarrage ;
- les résultats ne mélangent pas les organisations ou comptes ;
- les échecs par URL restent visibles ;
- aucun score global ne masque une couverture incomplète ;
- une campagne ne nécessite pas un appel MCP par URL depuis l’agent.

## Bloque

- MCP-03

