# Wayfinder Map — plateforme Holo-RGAA coordonnée

Statut : carte décisionnelle canonique. Le détail des choix appartient aux tickets liés ; les specs d'exécution sont dans `docs/specs/`.

## Destination

Faire converger MCP, API, CLI, orchestrateur, spider, stockage, rapports, plugins et clients autour d'un contrat production-ready : résultats traçables par compte/actif/campagne, autorisation cohérente, couverture honnête et surface adaptée à chaque persona.

## Notes

- Skills à appliquer : `wayfinder` pour les décisions, `to-spec` pour les specs, `to-tickets` pour les slices d'exécution.
- Domaines concernés : RGAA, SEO/AEO/GEO, RGESN, EAA, sécurité, performance, contenu, remédiation et multi-audit.
- Les clients distincts sont Claude Desktop Chat, Claude Code, Codex CLI/Desktop et ChatGPT/Codex desktop.
- Toute capacité avancée confirmée par le produit reste dans le périmètre, mais ne passe en production qu'après ses gates de preuve, d'autorisation et de réouverture.

## Decisions so far

- [Inventaire MCP](https://github.com/hacienda-1/Holo-RGAA/issues/1045) : la surface annoncée mélange noms canoniques, alias et outil développeur ; les alias ne peuvent pas être supprimés sans compatibilité.
- [Spec capacités avancées](./wayfinder-advanced-production-capabilities.md) : AEO/GEO, EAA, écritures, remédiation, ChatGPT, campagnes multi-domaines et déclarations sont dans le périmètre avec approbation et réouverture adaptées.
- [Spec publiée #1059](https://github.com/hacienda-1/Holo-RGAA/issues/1059) : version tracker prête à être découpée et exécutée.

## Not yet specified

- Le choix définitif entre score de campagne pondéré, matrice de scores et présentation exécutive.
- Les juridictions, sources et règles de validation habilitée de la première version EAA.
- L'allowlist initiale des connecteurs et les actions nécessitant toujours une confirmation interactive.
- Le périmètre exact du packaging ChatGPT et la matrice de support officielle.
- Les seuils de couverture, expiration et signataires pour chaque type de déclaration.
- Les budgets, quotas et seuils d'alerte d'exploitation pour les campagnes lourdes.

## Out of scope

- Confondre les scores SEO/AEO/GEO, RGESN, EAA, sécurité ou performance avec le taux RGAA.
- Publier une conclusion juridique ou une déclaration sans preuve, couverture et approbation exigées.
- Exposer des outils sensibles sans identité, scope, compte et actif autorisés.
- Supprimer immédiatement les alias MCP ou réécrire les moteurs d'audit existants.

## Frontier

Les issues ouvertes enfant du map, leurs dépendances natives et leur assignee GitHub sont la source de vérité de la prochaine décision. Les tickets d'exécution ne sont publiés qu'après stabilisation de la décision correspondante.
