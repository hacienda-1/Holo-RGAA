# Wayfinder Research — convergence plateforme MCP/API/CLI/multi-audit/personas

Date : 2026-12-21  
Révision : `9710e04`  
Méthode : quatre recherches de code parallèles (MCP, API/CLI, domaines métier, plateforme/qualité) puis consolidation.

## Questions de décision

### Q-GLOBAL-01 — Quelle est la sémantique officielle d’un batch ?

Le CLI `--urls-file` et le crawl assemblent un `AuditResult` de site. Le batch API, lui, fan-out des audits indépendants par URL, persiste chaque slot et calcule une moyenne des taux des URLs réussies. Ces deux comportements portent aujourd’hui des concepts proches mais des garanties différentes.

Décision proposée : nommer explicitement le batch API `fan-out indépendant` tant qu’il ne produit pas un audit de site global. Réserver `site_campaign` à un résultat avec couverture, critères transverses, échantillon et gate de complétude.

### Q-GLOBAL-02 — Une campagne partiellement réussie peut-elle être `Completed` ?

Le code peut terminer un batch avec des URLs `Failed` et `/results` calcule la moyenne des audits réussis. C’est acceptable pour un inventaire technique, mais dangereux si le consommateur interprète cette moyenne comme conformité globale.

Décision proposée : séparer `execution_completed` de `assessment_complete`, afficher le dénominateur et bloquer toute déclaration de conformité si une URL du périmètre est échouée, exclue ou non testée sans règle d’échantillonnage explicite.

### Q-GLOBAL-03 — Quelle frontière de confiance pour les tenants ?

Le batch vérifie l’organisation et le compte, mais le worker plateforme a relevé l’absence de RLS et des primitives PostgreSQL à contrôler pour les filtres `org_id`. Le mode SQLite est mono-instance et ne doit pas être présenté comme stockage multi-tenant.

Décision proposée : test de wiring obligatoire sur toutes les routes protégées, séparation explicite mono-user SQLite / PostgreSQL tenant, et décision RLS documentée avant déploiement multi-tenant.

### Q-GLOBAL-04 — Les connecteurs respectent-ils les identités ?

La recherche MCP a identifié un bypass P0 potentiel sur cinq opérations connecteur en mode identités. Les listes sont filtrées, mais les actions doivent être vérifiées à la frontière avant dispatch.

Décision proposée : aucune opération connecteur ne doit être exécutée sans scope, identité et compte résolu ; refus par défaut et tests négatifs obligatoires.

### Q-GLOBAL-05 — Quels clients et personas sont officiellement supportés ?

- Claude Desktop Chat : `.mcpb` signé ou configuration MCP locale ; le plugin seul ne fournit pas nécessairement le serveur MCP local.
- Claude Code : plugin/skills et serveur stdio déclaré.
- Codex CLI/Desktop : plugin marketplace, configuration MCP et skills ; contrat à tester séparément.
- ChatGPT/Codex desktop : ne pas déduire automatiquement le contrat Claude Desktop ; la matrice de support doit être versionnée.

Décision proposée : publier une matrice client × OS × transport × package × auth × persona et un smoke test par cible.

### Q-GLOBAL-06 — Quelle surface MCP est canonique ?

La liste expose des alias, `list_tools()` ne pagine pas, `group_gate` n’est pas un profil et les règles de licence `compte.*` contiennent des exemptions historiques. Le multi-audit n’est pas exposé en MCP.

Décision proposée : noms namespacés canoniques, alias HTTP temporairement compatibles, profils de découverte, workflow batch explicite, registre unique.

### Q-GLOBAL-07 — Qu’est-ce qu’un résultat de domaine ?

RGAA, SEO/AEO/GEO, RGESN, EAA, sécurité, performance, contenu et design system existent à des niveaux différents. SEO est pur et déterministe sur snapshot ; contenu est assisté et ne doit pas produire de pass/fail ; performance reste `à revoir` sans seuil configuré ; EAA reste bloqué par mappings/juridique incomplets.

Décision proposée : contrat commun de provenance, mais scores et verdicts séparés par domaine. Aucun domaine auxiliaire ne modifie le taux RGAA.

## Faits consolidés

| Surface | Fait vérifié | Trou principal |
|---|---|---|
| MCP stdio/HTTP | deux transports, dispatchs et tests distincts | parité de catalogue et schémas non garantie |
| MCP découverte | 59/60 noms, alias et `explore` | surface trop large, pas de profils, pagination absente |
| MCP autorisation | Bearer/identités HTTP, groupes/licences | bypass connecteurs potentiel, compte trop exempt |
| API batch | slots par URL, reprise lease, PostgreSQL JSONB | moyenne partielle et sémantique globale ambiguë |
| CLI | `urls-file` et crawl assemblent un site | contrat différent de l’API batch |
| Spider | egress et budgets bornés | couverture échantillon/timeout à exposer clairement |
| RGAA | 106 critères, gates et preuves | critères humains et limites Obscura restent réels |
| SEO/AEO/GEO | contrôles déterministes sur snapshot | pas encore mesure de visibilité réelle des assistants |
| RGESN | référentiel, preuves et rapports | consolidation et preuves terrain à renforcer |
| EAA | profil, crosswalk, dossier et readiness gate | mappings et validation juridique incomplets |
| Stockage | SQLite local et PostgreSQL | RLS/tenant boundary et rétention à verrouiller |
| Clients | Claude/Codex/ChatGPT visés | matrice de packaging et smoke tests incomplets |
| Exploitation | Basemind reconstructible, disque à 96 % | seuils, quotas et observabilité insuffisants |

## Trains de livraison coordonnés

### Train A — confiance P0

1. Protéger et tester le wiring des routes legacy `/audit`.
2. Corriger/vérifier le bypass des connecteurs par identité.
3. Figer la sémantique batch : fan-out indépendant versus campagne site.
4. Interdire qu’une moyenne partielle devienne une déclaration de conformité.
5. Vérifier l’isolation `org_id/compte_id` et décider RLS.

### Train B — contrat MCP P0/P1

1. Noms canoniques et aliases.
2. Registre unique licences/groupes/handlers/schémas.
3. Parité stdio/HTTP.
4. Profils de capacité.
5. Batch MCP explicite.
6. Catalogue/resources.

### Train C — expérience clients/personas P1

1. Matrice Claude Desktop Chat/.mcpb, Claude Code, Codex CLI/Desktop et ChatGPT/Codex desktop.
2. Packaging signé et versionné.
3. Auth/scopes/identité/compte par client.
4. Smoke test installation → découverte → audit → résultat.
5. Documentation persona par persona.

### Train D — domaines P1/P2

1. RGAA et couverture réelle.
2. SEO/AEO/GEO séparés et versionnés.
3. RGESN avec preuves et limites explicites.
4. EAA avec gates juridiques.
5. performance/contenu/design/remédiation sans faux verdict.
6. stockage, rétention, observabilité et exploitation.

## Issues nouvelles nécessaires

- P0 : [GLOBAL-04] isolation connecteurs et comptes par identité.
- P0 : [GLOBAL-05] contrat batch fan-out/site campaign et complétude.
- P0 : [GLOBAL-06] wiring legacy `/audit` et tenant boundary.
- P1 : [GLOBAL-07] parité MCP stdio/HTTP et schémas.
- P1 : [GLOBAL-08] matrice clients/personas et smoke tests de distribution.
- P2 : [GLOBAL-09] RLS, rétention, quotas et observabilité plateforme.

## Cartes existantes réutilisées

#180, #183, #247, #330, #500, #626, #942, #996, #1003, #1034–#1045, ainsi que les tickets EAA #811 et #815–#820.

