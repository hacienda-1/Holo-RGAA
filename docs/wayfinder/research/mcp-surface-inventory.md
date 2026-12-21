# Wayfinder Research — inventaire MCP et questions de surface

Date : 2026-12-21  
Révision inspectée : `9710e04`  
Scope : `rgaa-mcp`, `rgaa-mcp-http`, contrats et tests associés.

## Questions Wayfinder

### Q-MCP-01 — 60 outils correspondent-ils à 60 capacités ?

Non. `ToolServer::tool_names()` expose 59 noms dans le build normal et 60 avec `dev-explore`. La liste contient des noms namespacés, des alias non namespacés et un outil de développement. L’inventaire du code donne environ 36 opérations canoniques et 23 alias.

### Q-MCP-02 — Les alias sont-ils déjà un contrat public ?

Oui, partiellement. `groups::dispatch_name()` transforme les noms namespacés en noms de handler, et le transport HTTP accepte explicitement les formes namespacées et historiques. Les tests HTTP vérifient même la présence des deux formes. Conclusion : suppression immédiate interdite ; retrait de `tools/list` possible avec période de compatibilité.

### Q-MCP-03 — Existe-t-il déjà un filtrage par profil ?

Non. `available_tool_names()` filtre uniquement via `group_gate`. Il n’existe pas de sélection `minimal/a11y/seo/account/developer`. Les groupes de licence ne constituent pas un profil de découverte.

### Q-MCP-04 — La pagination MCP réduit-elle la surface exposée ?

Non. `list_tools()` ignore les paramètres de pagination et renvoie toute la liste avec `next_cursor = None`. La réduction doit donc se faire par catalogue/profil avant de traiter une pagination éventuelle.

### Q-MCP-05 — Les licences sont-elles alignées avec les capacités ?

Pas complètement. La fonction `tool_license()` traite de nombreuses opérations `compte.*` comme `Exempt` avec le commentaire qu’aucune feature dédiée n’existe encore. `run_analysis_plugin` apparaît dans plusieurs branches de compatibilité. Il faut tester l’unicité et la décision produit avant de modifier la facturation.

### Q-MCP-06 — Le multi-audit est-il déjà disponible dans MCP ?

Non. Le batch existe dans `rgaa-api` et `rgaa-orchestrator`, mais les noms `audit.batch_*` ne font pas partie du catalogue MCP. L’issue MCP-04 est donc une spécification d’exposition d’un workflow existant/à adapter, pas un simple renommage.

### Q-MCP-07 — Les lectures de référentiel sont-elles des ressources MCP ?

Non. Les critères, méthodologies et plugins sont des tools distincts. La consolidation en `catalog.search` ou en resources est une décision de surface, pas une optimisation déjà disponible.

## Preuves code

- `rgaa-mcp/src/server.rs:1382-1510` : listes de 59/60 noms.
- `rgaa-mcp/src/server.rs:1588-1593` : filtrage actuel limité au `group_gate`.
- `rgaa-mcp/src/server.rs:2324-2341` : `list_tools()` renvoie toute la liste et ne pagine pas.
- `rgaa-mcp/src/groups.rs:57-113` : groupes et dispatch des alias.
- `rgaa-mcp/src/license.rs:45-112` : règles de licence et raccourcis `compte`.
- `rgaa-mcp/tests/contract.rs:51` : contrat « every registered agent tool ».
- `rgaa-mcp-http/tests/http_transport.rs:105` : contrat HTTP de découverte des outils enregistrés.

## Décisions verrouillées

1. Le nombre à réduire est le nombre de noms découverts, pas le nombre de handlers internes.
2. Les alias HTTP restent compatibles pendant une phase annoncée, mais ne sont pas des outils MCP canoniques.
3. Le profil de découverte est indépendant de la licence et s’applique avant `tools/list`.
4. La licence reste appliquée lors de l’appel ; le profil ne constitue jamais une autorisation.
5. Le multi-audit nécessite un contrat MCP spécifique et des tests de cohérence avec l’API batch.
6. Les lectures de référentiel ne doivent pas être transformées en écriture implicite.

## Issues impactées

- #1034 : catalogue canonique et surface production.
- #1035 : retrait des alias de `tools/list` et `explore`.
- #1036 : registre unique, groupes et licences.
- #1037 : profils de capacités.
- #1038 : workflow multi-audit absent du catalogue MCP.
- #1039 : lectures de référentiel.
- #1040 : compte/connecteurs et exemptions de licence.

