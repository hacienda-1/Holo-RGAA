# MCP-05 — Regrouper les lectures de référentiel

Labels : `wayfinder:task`, `area:mcp`, `priority:P1`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

Les critères, méthodologies, plugins et exigences de référentiel occupent des entrées distinctes alors qu’ils sont principalement consultatifs.

## Travail

Regrouper les lectures sous `catalog.search` ou sous des ressources MCP, selon les capacités du transport. Conserver des filtres explicites par référentiel, critère, moteur et version.

## Critères d’acceptation

- les lectures ne sont plus exposées comme une dizaine d’outils distincts ;
- les résultats indiquent la version du référentiel ;
- les données sont déterministes et paginables ;
- les opérations d’écriture ou d’exécution restent séparées ;
- les anciens appels sont documentés comme dépréciés si leur compatibilité est conservée.

## Bloque

- MCP-02

