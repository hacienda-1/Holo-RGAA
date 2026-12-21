# MCP-02 — Registre unique et invariants dispatch/licence

Labels : `wayfinder:task`, `area:mcp`, `priority:P0`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

Les noms sont répétés dans le routeur, les groupes, les licences, les tests et les transports. Une nouvelle opération peut être exposée sans être correctement groupée, licenciée ou testée.

## Travail

Ajouter un registre interne unique décrivant au minimum : nom canonique, groupe, disponibilité, licence, schéma et handler. Générer ou dériver les catalogues de découverte et les contrôles d’admission à partir de ce registre.

## Critères d’acceptation

- un nom canonique ne peut apparaître qu’une fois ;
- chaque outil annoncé possède un groupe et une règle de licence explicite ;
- chaque route enregistrée possède un handler ;
- les alias compatibles ne sont pas comptés comme outils distincts ;
- un test échoue si un outil est ajouté au routeur sans contrat de licence ou de groupe ;
- les sorties `tools/list` et `available_tools()` restent cohérentes.

## Bloque

- MCP-01

