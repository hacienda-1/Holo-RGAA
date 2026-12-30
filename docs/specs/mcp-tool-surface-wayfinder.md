# Wayfinder spec — réduire et structurer la surface MCP

Statut : spécification priorisée, dérivée de l’inventaire du serveur MCP au commit `9710e04`.

Recherche Wayfinder : [`docs/wayfinder/research/mcp-surface-inventory.md`](../wayfinder/research/mcp-surface-inventory.md).

## Problème

Le serveur MCP expose 59 noms en production et 60 avec la feature `explore`. La surface réelle est plus petite : la liste contient des opérations métier et environ 23 alias historiques (`analyze`/`a11y.analyze`, `compte_list`/`compte.list_comptes_clients`, etc.). Les alias, les outils de lecture et les actions sensibles sont présentés au même niveau.

Conséquences : sélection d’outil moins fiable, descriptions plus coûteuses en contexte, contrat public difficile à maintenir, autorisations plus difficiles à auditer et risque de divergence entre MCP, HTTP, licences et tests.

## Décisions

1. Les noms namespacés sont les seuls noms exposés par `tools/list`.
2. Les alias historiques restent acceptés uniquement sur le transport HTTP pendant une période de compatibilité documentée ; ils ne sont plus annoncés au modèle.
3. `explore` reste développeur uniquement et n’est jamais exposé par le serveur de production.
4. Les catalogues et méthodologies sont des lectures de référence : ils sont regroupés dans une surface `catalog` ou exposés comme ressources si le transport le permet.
5. Les audits multi-URL sont exposés comme un workflow (`audit.batch_*`) et non comme une orchestration implicite par le modèle.
6. Les outils d’écriture de compte et de connecteurs sont isolés dans un profil authentifié distinct.
7. Aucun outil existant n’est supprimé de son implémentation avant que le contrat de compatibilité et les tests de dispatch soient passés.

## Questions résolues

- Les 60 noms ne sont pas 60 capacités : la liste comprend des alias et `explore`.
- Les alias sont déjà utilisés par le transport HTTP : ils doivent être dépréciés, pas supprimés brutalement.
- Le filtrage actuel par `group_gate` n’est pas un profil de découverte.
- La pagination MCP actuelle ne réduit pas la surface : `list_tools()` renvoie tout.
- Le multi-audit existe côté API/orchestrateur mais n’est pas exposé comme workflow MCP.
- Les règles de licence `compte.*` contiennent encore un raccourci `Exempt` à arbitrer.

## Priorité

### P0 — réduire le risque immédiat

- P0.1 : catalogue canonique namespacé et retrait des alias de `tools/list`.
- P0.2 : exclure `explore` de la surface production.
- P0.3 : test contractuel garantissant l’unicité d’un nom canonique par opération et la cohérence licence/groupe/dispatch.
- P0.4 : décider et tester explicitement la politique de compatibilité HTTP des alias.

### P1 — rendre la surface opérable

- P1.1 : profils de capacités (`minimal`, `a11y`, `seo`, `account`, `developer`).
- P1.2 : workflow batch (`audit.batch_run`, `audit.batch_status`, `audit.batch_result`, éventuellement `audit.batch_compare`).
- P1.3 : regrouper les lectures de référentiel sous `catalog.search` ou ressources.
- P1.4 : spécifier le contrat de cohérence entre le batch API/orchestrateur et les outils MCP.

### P2 — réduire la dette de contrat

- P2.1 : serveur/profil séparé pour comptes et connecteurs.
- P2.2 : dépréciation puis suppression des alias HTTP après la période annoncée.
- P2.3 : documentation générée à partir d’un registre unique des outils.

## Surface cible

Le profil minimal cible au plus 8 outils visibles :

- `audit.run`
- `audit.status`
- `audit.result`
- `audit.list`
- `audit.batch_run`
- `audit.batch_status`
- `audit.batch_result`
- `catalog.search`

Les profils spécialisés ajoutent uniquement leurs outils métier. La cible est de 20 à 28 outils visibles par profil, jamais 60.

## Profils implémentés (MCP-03)

`ToolServer::with_capability_profile` sélectionne `minimal`, `a11y`, `seo`, `account` ou `developer`; le binaire stdio `rgaa-mcp`, ainsi que `rgaa mcp-server` et `rgaa-mcp-http` (HTTP ou `--stdio`), acceptent `RGAA_MCP_PROFILE` ou `--profile` (défaut `developer`, valeur inconnue refusée au démarrage). Le défaut préserve les intégrations existantes; les serveurs de production peuvent choisir explicitement leur profil. Chaque filtre s'applique à la découverte et au dispatch MCP, y compris HTTP, avant le contrôle de groupe/licence. `minimal` expose cinq outils d'audit et de lecture RGAA, plus les trois outils `audit.batch_run`, `audit.batch_status` et `audit.batch_result` (MCP-04, #1038), soit huit outils, la cible. `a11y.get_test_methodology` est un outil de référence : il reste disponible dans les profils `a11y` et `developer`, pas dans `minimal`. `catalog.search` (MCP-05) pourra rejoindre ce profil dans son ticket.

## Hors périmètre

- Réécriture du moteur d’audit.
- Suppression immédiate des compatibilités HTTP.
- Ajout de nouvelles fonctions métier non nécessaires à la réduction de surface.
- Modification de la tarification ou des fonctionnalités de licence.

## Critères de sortie

- Le serveur production n’annonce aucun alias historique.
- Les alias HTTP sont testés pendant leur période de compatibilité et ont une date de retrait.
- La liste développeur est distincte de la liste production.
- Chaque opération a un seul nom canonique, un groupe, une règle de licence et un test.
- Un client peut choisir un profil sans recompiler le moteur.
- Un batch multi-URL peut être lancé, suivi et récupéré sans que l’agent orchestre URL par URL.
- Les actions sensibles ne sont pas visibles dans le profil minimal.

## Issues dérivées

- P0.1/P0.2 : catalogue MCP canonique et surface production minimale.
- P0.3 : contrat d’unicité et cohérence dispatch/licence.
- P1.1 : profils de capacités MCP.
- P1.2/P1.3 : workflow batch et regroupement des lectures.
- P2.1/P2.2/P2.3 : séparation compte/connecteurs, dépréciation et registre généré.

