# Wayfinder Map — plateforme Holo-RGAA coordonnée

Statut : carte globale décisionnelle après recherche parallèle MCP, API/CLI/multi-audit, domaines métier et plateforme/qualité.

Recherche source : [global-platform-convergence.md](../wayfinder/research/global-platform-convergence.md).

## Destination

Faire converger MCP, API, CLI, orchestrateur, spider, stockage, rapports, plugins et clients (Claude Desktop, Claude Code, Codex, ChatGPT/Codex desktop) autour d’un même contrat : un résultat traçable par compte/actif/campagne, une couverture honnête, une autorisation cohérente et une surface d’outils adaptée au persona.

## Non-négociables

- aucune déclaration RGAA au-delà de la couverture prouvée ;
- aucune observation SEO/AEO/GEO/RGESN/EAA ne modifie le taux RGAA ;
- aucun résultat d’un tenant ne traverse vers un autre tenant ;
- aucune action connecteur/compte sans identité, scope et compte autorisés ;
- aucun batch partiel présenté comme une conformité globale ;
- aucun client supporté sans test d’installation, découverte, appel et erreur d’authentification ;
- aucune surface MCP unique imposée à tous les personas.

## Périmètre produit confirmé

Les capacités suivantes sont explicitement **dans le périmètre production** :

- score global AEO/GEO ;
- automatisation juridique EAA ;
- actions d’écriture via connecteurs ;
- remédiation automatique ;
- connecteur ChatGPT validé ;
- campagnes multi-domaines consolidées ;
- déclarations automatiques.

Elles ne sont pas des raccourcis permissifs : chacune doit avoir un contrat de preuve, une autorisation, une version, une stratégie de reprise et un gate de publication. Une automatisation peut préparer, exécuter ou proposer une décision, mais elle ne doit pas fabriquer une preuve absente ni masquer une incertitude.

## Décisions et questions résolues

### D1 — Batch

L’API batch est un fan-out indépendant par URL. Le CLI `urls-file` et le crawl construisent un audit de site. Ces deux chemins doivent être renommés et rendus explicites. Une campagne site ne peut être déclarée complète que si son échantillon, ses critères transverses, ses exclusions et ses erreurs sont exposés.

### D2 — Complétude

`execution_completed` est distinct de `assessment_complete`. Une moyenne des URLs réussies est un indicateur d’exécution, jamais une déclaration de conformité.

### D3 — Autorisation

Les contrôles d’accès doivent être testés au wiring des routes et au dispatch des outils, pas seulement dans des helpers. Les connecteurs sont P0 car un bypass d’identité a été relevé par la recherche code.

### D4 — MCP

Les noms namespacés deviennent canoniques. Les alias restent temporairement compatibles sur HTTP mais ne sont plus annoncés. Les profils sont indépendants de la licence. Stdio et HTTP doivent partager un contrat testable.

### D5 — Clients/personas

Claude Desktop Chat, Claude Code, Codex et ChatGPT/Codex desktop sont des cibles distinctes. Un plugin, un serveur MCP local, un package `.mcpb` et une configuration HTTP ne sont pas interchangeables.

### D6 — Domaines

RGAA, SEO/AEO/GEO, RGESN, EAA, sécurité, performance, contenu, design system et remédiation partagent provenance et compte, mais pas leurs scores ni leurs statuts de conformité.

## Trains coordonnés

### Train A — confiance P0

`#1046` connecteurs → `#1047` legacy/tenant → `#1048` sémantique batch → révision `#1042` campagne globale.

### Train B — MCP P0/P1

`#1035` catalogue → `#1036` registre → `#1049` parité stdio/HTTP → `#1037` profils → `#1038` batch → `#1039` catalogues → `#1040` compte/connecteurs.

### Train C — clients P1

`#1050` matrice personas/clients, dépend de `#1049` et `#1037`, puis packaging et smoke tests existants `#568`, `#1018`.

### Train D — domaines P1/P2

RGAA : `#180 #183 #247 #330 #500`; SEO/AEO : `#626 #835–#837 #942`; EAA : `#171 #811 #815–#820`; agence/RGESN : `#996 #1003 #1030`; qualité/ops : `#1051 #1044`.

### Train E — capacités avancées de production

- AEO/GEO : score global reproductible, mais séparé du RGAA et accompagné de couverture, providers, langue, région et date.
- EAA : moteur de décision juridique versionné, avec sources, juridiction, échéance et approbation opposable.
- Connecteurs : écritures sous scopes minimaux, dry-run, idempotence, journal, rollback ou compensation.
- Remédiation : application automatique limitée à une allowlist, avec diff, tests, branche/PR et rollback.
- ChatGPT : connecteur officiellement validé avec auth, profils, limites de données et smoke tests.
- Multi-domaines : campagne consolidée avec séparation des domaines, déduplication, score par domaine et score de campagne documenté.
- Déclarations : génération automatique conditionnée par les gates, signature/revue et version des preuves.

## Matrice d’état

| Domaine | Déjà présent | Trou à combler | Priorité |
|---|---|---|---|
| RGAA | 106 critères, preuves, gates, revue humaine | couverture réelle et capacité navigateur | P0/P1 |
| Multi-audit | crawl, batch, reprise, limites | fan-out/site explicite, complétude, agrégat | P0 |
| MCP | stdio, HTTP, licences, groupes | alias, profils, parité, connecteurs | P0/P1 |
| API | routes, auth, PostgreSQL, batches | wiring legacy, RLS/tenant, export/rétention | P0/P2 |
| CLI | audits rapides/complets, urls-file, sitemap | alignement sémantique avec API/MCP | P1 |
| SEO/AEO/GEO | snapshots déterministes, robots, JSON-LD, PSI/CrUX | mesure de visibilité assistant et campagne | P1 |
| RGESN | référentiel, contrôles, rapports | consolidation et preuves terrain | P1 |
| EAA | profil, crosswalk, dossier, gates | mapping et validation juridique | P1 |
| Holo/RAG | providers, routage, LanceDB | mémoire intégrée, calibration et budgets | P1/P2 |
| Rapports | HTML/JSON/PDF/SARIF/JUnit | contrat campagne/provenance commun | P0/P1 |
| Clients | installateurs, plugins, `.mcpb`, stdio/HTTP | matrice officielle et smoke tests | P1 |
| Exploitation | Basemind reconstructible, limites réseau | disque, GC, quotas, métriques, RLS | P2 |

## Issues nouvelles

- [#1046](https://github.com/hacienda-1/Holo-RGAA/issues/1046) — autorisation connecteurs et comptes par identité — P0
- [#1047](https://github.com/hacienda-1/Holo-RGAA/issues/1047) — wiring legacy `/audit` et frontière tenant — P0
- [#1048](https://github.com/hacienda-1/Holo-RGAA/issues/1048) — contrat batch fan-out/site campaign — P0
- [#1049](https://github.com/hacienda-1/Holo-RGAA/issues/1049) — parité MCP stdio/HTTP — P1
- [#1050](https://github.com/hacienda-1/Holo-RGAA/issues/1050) — matrice clients/personas/distribution — P1
- [#1051](https://github.com/hacienda-1/Holo-RGAA/issues/1051) — RLS, rétention, quotas, observabilité — P2
- [#1052](https://github.com/hacienda-1/Holo-RGAA/issues/1052) — score global AEO/GEO — P1
- [#1053](https://github.com/hacienda-1/Holo-RGAA/issues/1053) — automatisation juridique EAA — P1
- [#1054](https://github.com/hacienda-1/Holo-RGAA/issues/1054) — écritures connecteurs — P0
- [#1055](https://github.com/hacienda-1/Holo-RGAA/issues/1055) — remédiation automatique — P1
- [#1056](https://github.com/hacienda-1/Holo-RGAA/issues/1056) — connecteur ChatGPT — P1
- [#1057](https://github.com/hacienda-1/Holo-RGAA/issues/1057) — campagnes multi-domaines — P1
- [#1058](https://github.com/hacienda-1/Holo-RGAA/issues/1058) — déclarations automatiques — P0

## Questions de grilling pour le périmètre avancé

- AEO/GEO : le score mesure-t-il la préparation technique, la visibilité observée, ou deux scores séparés ?
- EAA : l’automatisation peut-elle publier une conclusion juridique, ou seulement préparer une décision soumise à approbation ?
- Connecteurs : quelles écritures sont autorisées en première version et lesquelles exigent une confirmation interactive ?
- Remédiation : quelles classes de corrections sont autorisées en auto-application, et la sortie est-elle un patch local ou une PR ?
- ChatGPT : le connecteur cible-t-il un serveur HTTP distant, un package local, ou les deux ?
- Multi-domaines : veut-on un score de campagne pondéré, une matrice de scores, ou les deux ?
- Déclarations : qui signe, quelle preuve est exigée et quelle réouverture invalide automatiquement la déclaration ?

## Critères de sortie

La carte est satisfaite lorsque :

1. les P0 d’autorisation et de sémantique batch sont prouvés par tests d’intégration ;
2. MCP/API/CLI utilisent le même vocabulaire de campagne et de complétude ;
3. les clients supportés ont une matrice et un smoke test reproductible ;
4. les domaines partagent provenance et tenant sans mélanger leurs verdicts ;
5. les cartes existantes sont reliées à un train et aucune issue dupliquée n’est créée.

