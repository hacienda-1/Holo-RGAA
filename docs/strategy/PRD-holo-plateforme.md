# PRD — Holo : une plateforme MCP unifiée pour les agences, de l'audit à la recommandation

| | |
|---|---|
| **Statut** | **v2.9 brouillon** (2026-12-14). Document chapeau : il **réunit** le [PRD Europe](PRD-holo-rgaa-europe.md) v3.7 (version intermédiaire; la carte #401 vise une v4 après #414, #407, #413 et #567) et le [PRD Holo Compte](PRD-holo-compte-agences-esn.md) v2.3 (agences et ESN; validation juridique hc-10 et recherche de marque hc-12 restent ouvertes, hc-11 dépend de hc-10). Le `master` vérifié est à `6522d465`, qui fusionne #839 et le code #835–#837 avec l'import/croisement initial #827. Ces quatre issues restent ouvertes dans GitHub. PR #867 (`d7f38130`) est ouverte avec les checks principaux verts; CodeRabbit est `skipping`. PR #907 est ouverte et porte les règles TOML et la configuration organisationnelle pour #827; sa CI est encore en cours et l'intégration PostgreSQL doit être validée par CI avant clôture. Les tests ciblés précédents sur le worktree AEO comptaient 294 réussites et 8 ignorés; ils précèdent les corrections CodeRabbit en cours. Les portes Holo Compte restent ouvertes : parcours `/review` de démonstration à soumission désactivée, authentification sans distinction humain/agent, hook manquant, #572/#573/#574 et SkillEvaluator #738. Le worktree SERP cité dans les entrées antérieures est un état historique du 2026-12-12, non l'état courant d'AEO. Les validations et sujets explicitement différés sont listés en §14. |
| **Portée** | Vision, modèle de plateforme, architecture, ordre des domaines, état réel et dette bloquante, jalons. |
| **Entrées** | PRD Europe v3.7 · PRD Holo Compte v2.3 · [domaines cibles](domaines-cibles-et-ameliorations.md) · [socle d'audits métiers](socle-audits-metiers-agences-esn.md) · cartes Wayfinder ([PRD unique](../wayfinder/map-prd-unique-v3.1.md), [Holo Compte](../wayfinder/map-holo-compte.md), [SEO/AEO](../wayfinder/map-seo-aeo.md)) · ADR 0004 à 0006, [0008](../adr/0008-statut-et-perimetre-du-rgesn.md), 0009, 0010 · [rapport de débogage du 2026-12-04](../audits/bugs-rgaa-mcp-2026-12-04.md) · AEO vérifié sur `master` @ `6522d465` le 2026-12-14; changements supplémentaires sur `jamon8888/AEO` et PR #867 suivis distinctement · PR #782/#785 fusionnées, §5.2, §8.3, §12 et annexe A. |
| **Vocabulaire** | `GLOSSARY.md`, plus les termes de ce document : *Cycle*, *Étape du cycle*, *Domaine*, *Famille de domaines*, *Visibilité du site*, *Mode Local*, *Mode Instance*. |

Convention de preuve, reprise du PRD Europe : **[code]** constaté dans le dépôt · **[mesure]** mesuré · **[débogage]** constaté pendant le débogage du 2026-12-04 · **[recherche]** note de recherche · **[hypothèse]** à valider · **[ouvert]** sans réponse.

---

## 0. Décisions

### 0.1 Décisions héritées et ADR de cadrage

| Source | Décisions | Rappel |
|---|---|---|
| PRD Europe | D1 à D9 | Offres Souveraine et Confort ; l'agent guide, l'humain décide hors bande ; crédits à plafond dur ; pilote M1 sur cabinets d'audit RGAA/EAA ; Mistral Large 4 juge par défaut ; taux de réouverture ; alimenter Ara ; pas de démonstration avant les correctifs de D9 |
| PRD Holo Compte | DC-1 à DC-12, S-1 à S-6, hc-06 à hc-09 | Instance gérée par agence (Confort, OVHcloud UE) ; BYOK par défaut ; une page de revue à trois files ; paliers, unité = compte client suivi ; nom Annalysa (antériorité en cours) |
| ADR 0008 (brouillon) | Statut et périmètre du RGESN | À compléter et faire accepter par une personne qualifiée avant de fixer critères, références légales ou numéros RGESN; #610 ouvert |
| ADR | [0004](../adr/0004-le-modele-ne-chiffre-pas-les-opportunites.md), [0005](../adr/0005-un-moteur-des-plugins-de-domaine.md), [0006](../adr/0006-skillevaluator-evalue-les-plugins.md), [0009](../adr/0009-contrat-de-stockage-local-et-instance.md), [0010](../adr/0010-decision-de-revue-humaine-hors-du-chemin-agent.md) | Le modèle ne chiffre pas ; un seul moteur MCP ; SkillEvaluator évalue les plugins ; stockage Local/Instance ; revue signée hors chemin agent |

### 0.2 Décisions nouvelles (2026-12-04)

| ID | Décision | Pourquoi |
|---|---|---|
| **U-1** | **Un cycle commun à tous les domaines** : Capturer → Auditer → Évaluer → Recommander → Remédier → Vérifier → Suivre. Les outils MCP sont **les verbes du cycle** ; le **domaine est un paramètre**, ouvert par la licence. Le brouillon d'ADR 0007 qui la formalisait a été abandonné (PR #649, contradiction non résolue avec l'ADR 0005). | Onze jeux d'outils `a11y.*`, `deliv.*`… multiplient les skills, les tests et les erreurs d'agent ; une agence vend un parcours, pas onze outils |
| **U-2** | **La première famille de domaines est la « Visibilité du site »** : accessibilité (existant), éco-conception RGESN, performance structurelle, SEO technique et lisibilité par les moteurs IA. | Une seule capture les nourrit toutes ; c'est la vague V1 des [domaines cibles](domaines-cibles-et-ameliorations.md) §6 ; le RGESN est le référentiel le plus proche du RGAA ([socle](socle-audits-metiers-agences-esn.md) §5). Le développement a **déjà commencé dans ce sens** : #608 à #612 ouvertes le 2026-12-04, PR #616 (capture réseau), #615 fusionnée (identifiants qualifiés) |
| **U-3** | **Un seul contrat de stockage, deux modes** : *Mode Local* (SQLite au schéma aligné sur Postgres, palier gratuit) et *Mode Instance* (API + Postgres de l'instance, Confort). Le même contrat sert le MCP stdio, le MCP HTTP, le CLI et le TUI. | Constat [débogage] : aujourd'hui, le MCP n'enregistre rien, le TUI a son SQLite et l'API son Postgres, sans lien |
| **U-4** | **Un plugin socle déclare le moteur une seule fois** ; les plugins de domaine et le plugin Compte n'ont pas de `.mcp.json`. | Constat [débogage] : deux plugins installés lancent deux moteurs, chacun avec son budget de navigateurs |
| **U-5** | **Un jalon J-1 « Assainissement » précède tout le reste** : constats B1 à B11 (§7), dont trois déjà suivis en issues (#613, #560, #244), écoute par défaut de l'API (prd-04, reste de F-ASN-8), stockage des secrets. | Sans lui, un audit multi-pages échoue après la première analyse, et rien n'est conservé |
| **U-6** | **Le parcours agence vit dans le plugin Compte**, organisé par persona (§4) et par étape du cycle (§5). | ADR 0005 et hc-09 : comptes clients, catalogue et brief relèvent du Compte |

**Ce qui change dans les jalons du PRD Holo Compte** : J0a y commençait par la délivrabilité et la sécurité passive (PRD Compte §12). Avec U-2, **la famille Visibilité passe devant** ; délivrabilité et sécurité passive glissent d'un jalon. Selon prd-05, M1 garde la revue humaine signée et le lint statique seul en CI; #572/#573 sont des portes de lancement. D5/CI avec IA passe en M2. La calibration 19→106 est retirée selon D7/F-LLM-9; le benchmark comparatif de #06 reste distinct. Les dates restent conditionnées à une estimation de capacité.

---

## 1. Résumé

Holo donne aux **agences digitales et aux ESN** un seul moteur, branché dans leurs agents (Claude, Codex, navigateur), qui **mesure** le site d'un client sur plusieurs domaines, **prouve** chaque constat, **fait décider** les points de jugement par un humain, puis **transforme** les constats en recommandations, en correctifs vérifiés et en propositions commerciales chiffrées par le catalogue de l'agence.

La première offre couvre la **visibilité du site** : est-il accessible (RGAA/EAA), sobre (RGESN), rapide par construction, et lisible par les moteurs de recherche et les moteurs de réponse IA ? Une seule visite du site alimente les quatre domaines.

---

## 2. Problème

1. **Pour l'agence** : chaque domaine a son outil, son format de rapport et sa méthode. L'agence ne sait pas relier un constat technique à ce qu'elle peut vendre, ni prouver ce qu'elle affirme devant le client. [recherche, [étude](etude-existant-offres-agences-esn.md)]
2. **Pour le produit, aujourd'hui** [débogage] : le moteur d'accessibilité est solide, mais il est **morcelé**. Trois stockages sans lien, deux moteurs lancés par deux plugins, un audit multi-pages qui échoue après la première analyse, et un parcours qui ne dit pas qui fait quoi. Le détail est en §7.

---

## 3. Objectifs et non-objectifs

**Objectifs**
- O-1 : un utilisateur d'agence réalise un **audit Visibilité complet** (quatre domaines) d'un site client, de l'offre au rapport, dans un seul parcours guidé.
- O-2 : chaque constat présenté au client remonte à une **preuve hachée** et, pour un jugement, à une **décision de revue** (R1 à R8).
- O-3 : chaque recommandation chiffrée vient du **catalogue validé** de l'agence (R9).
- O-4 : un audit lancé depuis n'importe quelle surface (MCP, CLI, TUI, API) est **conservé et relisible** (U-3).
- O-5 : ajouter un domaine = ajouter ses contrôles et un plugin de skills, **sans nouvel outil MCP** (U-1).

**Non-objectifs** : ceux des deux PRD (analytics sociaux, pilotage de campagnes, base de leads ; pas de score de « visibilité IA » ni de positions dans les réponses des assistants, cf. [recommandations](recommandations-metiers-agences.md) §2.2) ; pas de Core Web Vitals tirés d'Obscura (R14).

---

## 4. Personas et rôles

| Persona | Source | Ce qu'il fait dans le cycle | Ce qu'il refuse |
|---|---|---|---|
| **Dirigeant d'agence** | PRD Compte §4 | Valide le catalogue et les prix ; reçoit le brief et décide de la proposition | Paramétrer un outil ; un chiffre faux devant un client |
| **Chef de projet / account manager** | PRD Compte §4 | Crée le compte client, cadre l'audit, trie, livre le rapport | Faux positifs |
| **Auditeur·rice** (et rôle *Relecteur*) | PRD Europe §4, hc-07 | Conduit l'audit, réalise les tests manuels, pose les décisions de revue, signe | Un verdict de modèle présenté comme une décision |
| **Développeur intégrateur** | PRD Compte §4, PRD Europe §4 | Applique les correctifs validés en PR, fait vérifier | Un correctif appliqué sans revue |
| **Agent de service public novice** (DSI publique) | Epic [#566](https://github.com/jamon8888/Holo-RGAA/issues/566), [#567](https://github.com/jamon8888/Holo-RGAA/issues/567) | Conduit lui-même l'audit de son service, assisté pas à pas, puis publie la déclaration | Une fausse confiance : un statut proposé qui passe pour une décision |
| **Compte client** (destinataire) | PRD Compte §4 | Reçoit rapport, déclaration, brief | Jargon, alarmisme |
| Responsable conformité, Lead DevOps, Admin de compte, Partenaire cabinet, Directeur de BU et Ingénieur d'affaires ESN | Deux PRD | Inchangés ; ESN au jalon J2 | — |

Le *Relecteur* est un **rôle**, pas un persona : tout membre authentifié de l'agence peut l'endosser (hc-07).

Les deux personas du pilote de parcours ([#566](https://github.com/jamon8888/Holo-RGAA/issues/566)) sont **novices** : l'agent de service public et l'auditeur d'agence. Le parcours guidé (F-PAR) est donc conçu pour quelqu'un qui ne connaît pas l'ordre des outils ni le RGAA, ce qui rejoint l'objectif de l'epic [#562](https://github.com/jamon8888/Holo-RGAA/issues/562).

---

## 5. Le modèle de plateforme

### 5.1 Le cycle

| Étape | Ce que fait le moteur | Ce que fait l'humain | Outil MCP (U-1) | Exigences d'origine |
|---|---|---|---|---|
| **Capturer** | Une visite : DOM, styles, arbre d'accessibilité, réseau, captures d'écran ; preuves hachées | Choisit l'échantillon de pages | `capture` | F-MES-1 à 6, R4 |
| **Auditer** | Applique les contrôles des domaines demandés ; verdicts *Automatiques*, `review` pour les *Assistés* | — | `audit { url, domains[], audit_type }` | F-AUD-x, R1, R2 |
| **Évaluer** | Ordonne la file de revue ; calcule taux (domaines calibrés) ou maturité (autres) | Pose les décisions de revue, hors agent | `evaluate` (lecture seule), page de revue | F-VIS-8 à 10, R3, R5, R7 |
| **Recommander** | Relie verdicts et décisions aux leviers et aux offres du catalogue | Valide offres et prix | `recommend` | F-OPP-x, F-LEV-x, R8, R9, R13, ADR 0004 |
| **Remédier** | Propose un correctif localisé dans le code | Approuve ; livré en PR | `remediate`, `source_map` | F-REM-x, R6 |
| **Vérifier** | Re-capture et compare à l'audit de référence | Confirme | `verify` | F-REM-x |
| **Suivre** | Écarts dans le temps, veille réglementaire | Décide des relances | `watch` | F-VEI-x, F-CPT-x |
| **Rapporter** | Rapport, grille, déclaration, brief | Approuve avant envoi | `report`, `compte_brief` | F-PRV-x, F-COM-x, R10, R11 |

Les outils transverses restent : `list_criteria` / `list_controls`, `get_test_methodology`, `lint_static`, `compte_*`, `get_audit_result`, `list_audit_results`.

### 5.2 Les domaines de la famille Visibilité

| Domaine | Paramètre | Référentiel | Captures | Automatisation | État |
|---|---|---|---|---|---|
| Accessibilité | `a11y` | RGAA 4.1.2, EAA, WCAG 2.2 (mapping) | DOM, styles, AX, captures, IGT clavier | A / As / I | [code] existant, à assainir (§7) |
| Éco-conception | `eco` | RGESN ([ADR 0008 en brouillon](../adr/0008-statut-et-perimetre-du-rgesn.md) : statut et périmètre à confirmer) | Réseau (I1), DOM | A / As | À construire après #610; capture réseau d'abord |
| Performance structurelle | `perf` | Poids, requêtes, formats, cache, scripts bloquants | Réseau (I1) | A | À construire ; jamais de CWV (R14) |
| SEO technique et moteurs IA | `seo` | Statuts, redirections, liens cassés, données structurées, directives robots par robot IA, `llms.txt` (lecture) ; visibilité du HTML brut face au rendu | DOM, réseau, robots | A / As | #835–#837 et l'import/croisement initial #827 sont intégrés à `master` par #839 (`6522d465`); leurs issues restent ouvertes. PR #907 ajoute les règles validées et la configuration par organisation de #827; revue et CI de cette PR en cours |

Identifiants qualifiés par référentiel (`rgaa:1.1.1`, `rgesn:…`) : prérequis de `eco` ([socle](socle-audits-metiers-agences-esn.md) A1, F-REF-1).

### 5.3 Les familles suivantes

Inchangées sur le fond, réordonnées après Visibilité : **Confiance** (traceurs et consentement, sécurité passive, délivrabilité, souveraineté), **Conversion et contenu** (UX, contenu, médias, design system), **Socle technique ESN** (stack, dépôt et SBOM, run). Le détail des domaines reste celui des [domaines cibles](domaines-cibles-et-ameliorations.md) §4.

---

## 6. Architecture

```
 Surfaces : Claude / Codex (MCP stdio) · extension navigateur (MCP HTTP) · CLI · TUI · API REST · page de revue
                                   │
 Plugins (orchestration seulement, DC-4)
   holo-socle ........ déclare le moteur (seul .mcp.json, U-4) ; diagnostic d'installation
   holo-a11y / eco / perf / seo ... skills et agents par domaine (aujourd'hui : rgaa-consultant, acces-accessibility, rgaa-codex)
   holo-compte ....... parcours agence par persona, catalogue, brief, veille (aujourd'hui : rgaa-compte)
                                   │ un moteur, outils = verbes du cycle, domaine en paramètre (U-1)
 ┌─────────────────────────────────┴──────────────────────────────────────────┐
 │ Moteur holo-mcp (Rust, aujourd'hui rgaa-mcp)                                 │
 │  Capture : Obscura (pool de navigateurs partagé) + collecteurs réseau/domaine│
 │  Contrôles par domaine, en données (F-REF-1) → bundle unique haché            │
 │  Garde-fous : fusion déterministe, R1–R14, contrôleur                         │
 │  Contrat de stockage (U-3) ─┬─ Mode Local : SQLite (~/.holo)                  │
 │                             └─ Mode Instance : API /v1 (clé, portées)         │
 └──────────────────────────────────────────────────────────────────────────────┘
                                   │ Mode Instance
 Instance de l'agence (OVHcloud UE, DC-9) : rgaa-api + Postgres (organisations, comptes clients,
 actifs, bundles, findings, checkpoints, versions, journaux) · passerelle LLM · page de revue
```

**Règles d'architecture**
1. Les agents orchestrent et rédigent ; le moteur mesure, rend les verdicts *Automatiques*, chiffre et contrôle.
2. Les outils exposés aux agents **n'écrivent ni statut, ni prix, ni validation** (R7, R9, R10).
3. **Un pool de navigateurs par moteur**, partagé par tous les outils ; il se relance s'il meurt (B1, B2).
4. Le Mode Instance n'utilise que les routes `/v1/…` authentifiées, jamais `/audit` (route historique, désormais derrière la même clé Bearer).
5. Un secret (clé LLM, clé d'instance) ne vit **que** dans le trousseau système ou un fichier `600` dédié, lu au démarrage (B7).

---

## 7. État réel et dette bloquante (débogage du 2026-12-04)

Mesuré sur `master` @ `333514b`, binaire `rgaa-mcp 0.1.0`, `obscura 0.2.4`, 12 CPU. Détail, reproductions et pistes : [rapport de débogage](../audits/bugs-rgaa-mcp-2026-12-04.md).

### 7.1 Ce qui fonctionne
`get_test_methodology`, `lint_static`, `list_analysis_plugins`, `run_analysis_plugin` (221 mesures de contraste sur ameli.fr), `analyze` sur un serveur neuf ; MCP HTTP en service systemd (`127.0.0.1:3917`, jeton obligatoire, proxy HTTPS `:3918`) ; clé Mistral valide et trois modèles disponibles (`mistral-large-4`, `zai-glm-5-3-flash`, `voxtral-mini-transcribe-3`).

### 7.2 Dette bloquante → jalon J-1

« Issue » = ticket GitHub existant ; **nouveau** = constat du débogage sans ticket (à créer, annexe A).

| ID | Gravité | Constat | Cause | Issue | Exigence |
|---|---|---|---|---|---|
| **B1** | Bloquant | Après un `analyze`, tout `audit_url` échoue : « worker budget exhausted » | `WorkerLease::acquire` donne tout le budget au premier pont ; l'orchestrateur ouvre un second pont | **nouveau** ; la contre-pression par `Semaphore` est déjà le contrat visé par [#38](https://github.com/jamon8888/Holo-RGAA/issues/38) | **F-ASN-1** |
| **B2** | Majeur | Un pool mort n'est jamais relancé (zombie, workers orphelins) | `LazyObscuraBridge.started` jamais remis à faux | **nouveau** ; voisin de [#244](https://github.com/jamon8888/Holo-RGAA/issues/244) A1 (orphelins au `Drop`, corrigé) et A2 (adoption d'un serveur étranger) | **F-ASN-2** |
| **B3** | Majeur | `get_audit_result` renvoie toujours `null` ; `audit_url` ne garde pas le détail par critère | `NoOpStorageService` dans les deux serveurs MCP | [#244](https://github.com/jamon8888/Holo-RGAA/issues/244) B1 ; dossier durable de l'epic [#562](https://github.com/jamon8888/Holo-RGAA/issues/562) | **F-ASN-3** |
| **B4** | Majeur | IGT clavier : « aucun élément interactif » sur une page pleine de liens | **Obscura en headless ne déplace pas le focus sur un Tab synthétique**, avec ou sans `code` et `vkey` (établi dans [#29](https://github.com/jamon8888/Holo-RGAA/issues/29), 0.2.0 et 0.2.2). Le moteur lit alors `null` comme une valeur et conclut à tort, au lieu de dire que le test n'a pas pu s'exécuter | [#29](https://github.com/jamon8888/Holo-RGAA/issues/29), [#264](https://github.com/jamon8888/Holo-RGAA/issues/264) | **F-ASN-4** |
| **B5** | Mineur | Message de licence de `source_map` qui nomme « remediation » | Porte de licence partagée | **nouveau** | **F-ASN-5** |
| **B6** | Mineur | Comptes non configurés signalés comme `INVALID_INPUT` | Mauvais code d'erreur | **nouveau** ; taxonomie d'erreurs de [#63](https://github.com/jamon8888/Holo-RGAA/issues/63) (architecture ancienne, cf. annexe A) | **F-ASN-5** |
| **B7** | Majeur (sécurité) | Clé LLM en clair dans `llm.env`, deux copies `.bak`, et des copies dans des caches d'outils | Pas de trousseau côté MCP | [#605](https://github.com/jamon8888/Holo-RGAA/issues/605) (clé lisible par d'autres) ; question tranchée côté navigateur en [#496](https://github.com/jamon8888/Holo-RGAA/issues/496) | **F-ASN-6** |
| **B8** | Majeur | Deux plugins installés lancent deux moteurs | `.mcp.json` dans `rgaa-consultant` **et** `rgaa-compte` | **nouveau** | **F-ASN-7** |
| **B9** | Bloquant (R9) | `compte_brief` affiche un prix, une offre et une validation fournis par le modèle | L'outil accepte des opportunités construites par l'appelant | [#613](https://github.com/jamon8888/Holo-RGAA/issues/613) (P0) | **F-ASN-9** |
| **B10** | Majeur | Avec `mistral-large-4`, 64 critères sur 106 perdent leur estimation (blocs `thinking`, budget de tokens, délai) | Format de réponse et paramètres de complétion. Le format est déjà lu dans `rgaa-agent/src/http.rs` sur `origin/master` ; paramètres et séparation restent ouverts | [#560](https://github.com/jamon8888/Holo-RGAA/issues/560), [#557](https://github.com/jamon8888/Holo-RGAA/issues/557), [#558](https://github.com/jamon8888/Holo-RGAA/issues/558) | **F-ASN-10** |
| **B11** | Majeur | `audit_url` n'a aucun délai maximal | — | [#244](https://github.com/jamon8888/Holo-RGAA/issues/244) A3 | **F-ASN-1** (même chantier que le pool) |
| **prd-04** | Majeur avant pilote | L'API écoute sur `0.0.0.0:3000` par défaut (`rgaa-api/src/main.rs`). **Corrigé depuis la carte prd-04 [code, `origin/master`]** : `/audit` et `/v1/batches` sont derrière `auth_middleware` (`rgaa-api/src/lib.rs`) et l'URL est validée par `validate_audit_url` (`routes.rs`) | Adresse d'écoute par défaut | Lot A2 (carte PRD unique), [#629](https://github.com/jamon8888/Holo-RGAA/issues/629) | **F-ASN-8** |

Note de configuration constatée : la configuration locale (`RGAA_LLM_TIMEOUT_SECS=240`, `RGAA_LLM_MAX_TOKENS=8192`, `RGAA_LLM_REASONING_EFFORT=medium`) contourne déjà deux des trois causes de B10 ; ces valeurs ne sont écrites nulle part dans la documentation d'installation.

---

## 8. Exigences fonctionnelles

Les exigences des deux PRD restent valables sous leurs identifiants. Celles-ci s'y ajoutent.

### 8.1 Assainissement (`F-ASN`) — jalon J-1

| ID | Exigence | Prio | Critère d'acceptation |
|---|---|---|---|
| F-ASN-1 | Un seul pool de navigateurs par moteur, partagé par `analyze`, `audit`, `run_analysis_plugin` et l'orchestrateur ; ou un bail partiel avec attente bornée | P0 | `analyze` puis `audit_url` dans la même session : les deux réussissent (reproduction JSON-RPC du rapport) |
| F-ASN-2 | Contrôle de vie du pool avant usage ; relance et restitution du bail ; aucun zombie | P0 | Test : tuer le pool, rappeler `analyze` → succès |
| F-ASN-3 | Contrat de stockage U-3 : `save_audit`, `get_audit`, `list_audits`, en Mode Local et en Mode Instance ; `audit` renvoie `stored` et `storage_error` | P0 | Un audit lancé par le MCP est relu par `get_audit_result` et accepté par `verify_fix` dans les deux modes |
| F-ASN-4 | IGT clavier honnête : si le focus ne bouge pas après un Tab, le résultat est « non exécutable sous Obscura » (jamais « aucun élément interactif ») ; preuve de déplacement du focus par le harnais de [#29](https://github.com/jamon8888/Holo-RGAA/issues/29), sinon bascule sur un Chrome admis par le registre | P0 | Page fixe à 3 liens : 3 éléments si le focus bouge, statut « non exécutable » sinon ; aucun faux « aucun élément » |
| F-ASN-5 | Messages d'erreur qui nomment l'outil, la `Feature` de licence ou les variables manquantes | P1 | Tests sur chaque message |
| F-ASN-6 | Secrets lus depuis le trousseau ou un fichier `600` unique ; aucun `.bak` créé par les outils ; procédure de rotation | P0 | Contrat : aucune clé dans les fichiers suivis ; doc d'installation |
| F-ASN-7 | Plugin socle unique déclarant le moteur ; les autres plugins en dépendent | P0 | Deux plugins installés → un seul processus moteur |
| F-ASN-9 | `compte_brief` ne prend que des références (`regle_id`, actif, empreintes) et résout offre, prix et validation depuis le catalogue de l'instance ([#613](https://github.com/jamon8888/Holo-RGAA/issues/613)) | P0 | Tout champ prix, offre ou validation fourni par l'appelant est refusé |
| F-ASN-10 | Mistral Large 4 rend une estimation pour chaque critère assisté : paramètres alignés, thinking séparé du verdict ([#557](https://github.com/jamon8888/Holo-RGAA/issues/557), [#558](https://github.com/jamon8888/Holo-RGAA/issues/558), [#560](https://github.com/jamon8888/Holo-RGAA/issues/560)) ; valeurs recommandées documentées dans l'installation | P0 | Reproduction de #560 : 106 critères estimés |
| F-ASN-8 | Lot A2, **reste** : écoute `127.0.0.1` par défaut (`LISTEN_ADDR` explicite pour exposer). L'authentification de `/audit` et `/v1/batches` et la validation d'URL sont déjà en place : les couvrir par des tests de route s'ils manquent | P1 | Test de l'adresse par défaut ; tests de route 401 et URL privée |

### 8.2 Cycle unifié (`F-CYC`)

| ID | Exigence | Prio | Critère d'acceptation |
|---|---|---|---|
| F-CYC-1 | Outils verbes du cycle avec paramètre `domains` ; un domaine non couvert par la licence est refusé avec la `Feature` manquante | P0 | Schéma MCP ; test de refus |
| F-CYC-2 | Une capture alimente tous les domaines demandés ; un bundle unique | P0 | Un audit `a11y`+`perf` = une seule visite par page |
| F-CYC-3 | Compatibilité : les outils actuels (`audit_url`, `analyze`, `verify_fix`…) restent comme alias pendant une version, marqués dépréciés | P1 | Les skills existants passent SkillEvaluator Tier 1 sans modification |
| F-CYC-4 | Domaines non calibrés : maturité et preuves, **pas de taux** | P0 | Garde-fou §7.2 des domaines cibles |

### 8.3 Domaines Visibilité (`F-VISD`, distinct de `F-VIS`, la page de revue du PRD Europe)

| ID | Exigence | Prio | Critère d'acceptation |
|---|---|---|---|
| F-VISD-1 | Capture réseau dans Obscura : requêtes et mesures disponibles (I1). PR [#616](https://github.com/jamon8888/Holo-RGAA/pull/616) fusionnée ; `capture_network` et ses tests existent, mais l'orchestrateur ne consomme pas encore ce journal dans les résultats d'audit. L'issue [#608](https://github.com/jamon8888/Holo-RGAA/issues/608) est fermée. | P0 | Raccorder le journal à la capture/bundle d'audit et prouver les mesures par fixtures `rgaa-test-corpus` ; documenter les limites de la source réseau |
| F-VISD-2 | Domaine `perf` : poids, nombre de requêtes, formats d'image, cache, scripts bloquants ([#611](https://github.com/jamon8888/Holo-RGAA/issues/611), toujours ouverte ; la dépendance de capture #608 est fermée) | P0 | Aucun libellé CWV dans les sorties (R14) ; seuils lus en données, validés par l'agence |
| F-VISD-3 | Identifiants qualifiés par référentiel (F-REF-1 ; tranche 1 livrée par [#615](https://github.com/jamon8888/Holo-RGAA/pull/615), tranche 2 toujours suivie par [#609](https://github.com/jamon8888/Holo-RGAA/issues/609)), puis domaine `eco` sur le RGESN ([#612](https://github.com/jamon8888/Holo-RGAA/issues/612), ouverte), **après** confirmation du statut et du périmètre ([#610](https://github.com/jamon8888/Holo-RGAA/issues/610), décision humaine) | P1 | Fixtures pass/fail par critère RGESN couvert ; aucun numéro de critère écrit de mémoire |
| F-VISD-4 | Domaine `seo` : [#626](https://github.com/hacienda-1/Holo-RGAA/issues/626) reste le parent; PR [#839](https://github.com/hacienda-1/Holo-RGAA/pull/839) est fusionnée dans `master` (`6522d465`) et apporte #835–#837 ainsi que l'import/croisement initial de #827. Ces quatre issues restent ouvertes dans GitHub. PR [#867](https://github.com/hacienda-1/Holo-RGAA/pull/867) (`d7f38130`) porte des corrections de revue CodeRabbit; elle reste ouverte avec Build & Test, Clippy, Format, E2E navigateur et garde Windows au vert, tandis que le statut CodeRabbit est `skipping`. Le worktree `jamon8888/AEO` ajoute une migration et des routes admin par organisation pour les règles TOML versionnées, ainsi que l'offre/levier validés et leur activation/désactivation; les tests ciblés passent (294, 8 ignorés), mais ces changements ne sont pas poussés, n'ont pas de PR ni de CI distante, et le test PostgreSQL n'a pas été exécuté faute de `DATABASE_URL`. OAuth Search Console et import JSON hors ligne à empreinte SHA-256 restent les sources; seuls les hashes des requêtes sont sérialisés. Les gaps exigent une ligne query/page, une preuve SEO complète et un robot autorisé; les autres cas restent à revoir. Voir la [carte Wayfinder](../wayfinder/map-seo-aeo.md) et la [spec](../superpowers/specs/2026-12-11-seo-aeo-domain-design.md). | P1 | Preuves par page et fixtures pour chaque statut ; aucun score de « visibilité IA » ni classement dans les réponses d'assistants. Les observations SEO n'entrent pas dans les métriques de conformité RGAA. |
| F-VISD-5 | Rapport Visibilité unique, quatre domaines, avec pour chacun taux ou maturité selon F-CYC-4 | P1 | Rapport sur un compte doré ; non livré |

### 8.4 Parcours agence (`F-PAR`)

| ID | Exigence | Prio | Critère d'acceptation |
|---|---|---|---|
| F-PAR-0 | **Dossier de mission** durable et versionné : client, périmètre autorisé, référentiel et moteur, échantillon justifié, matrice page × test, environnements, auteurs et relectures. C'est l'état que lit le parcours (epic [#562](https://github.com/jamon8888/Holo-RGAA/issues/562)) | P0 | Suspendre et reprendre un dossier sans l'historique de conversation |
| F-PAR-1 | `/holo-compte:onboarding` : demande le rôle, lit l'état du compte client dans l'instance, propose l'étape suivante du cycle qui revient à ce rôle, sinon dit à qui passer la main | P0 | Spec [onboarding](../superpowers/specs/2026-12-04-onboarding-parcours-agence-design.md) ; SkillEvaluator Tier 1 ≥ 70 |
| F-PAR-2 | Prérequis vérifiés au premier lancement : moteur, Obscura, LLM, licence, mode de stockage, instance | P0 | Chaque échec renvoie la procédure correspondante |
| F-PAR-3 | Le skill `catalogue` (ex-`onboarding` du plugin accessibilité) rejoint le plugin Compte | P0 | Plus aucune mention d'`onboarding` dans `rgaa-consultant` |
| F-PAR-4 | Lien natif audit ↔ compte client, porté par le dossier de mission (F-PAR-0), au lieu du rapprochement par URL | P1 | Migration Postgres ; `list_audits { compte_id }` |
| F-PAR-5 | Étapes Évaluer et Rapporter du parcours : tests humains et assistés guidés critère par critère ([#563](https://github.com/jamon8888/Holo-RGAA/issues/563)) ; dossier de sortie et publication avec validation humaine ([#565](https://github.com/jamon8888/Holo-RGAA/issues/565)) ; documents fournis tracés ([#564](https://github.com/jamon8888/Holo-RGAA/issues/564)) | P0 | Critères des epics |
| F-PAR-6 | Pilote du parcours avec les deux personas novices ([#566](https://github.com/jamon8888/Holo-RGAA/issues/566)) | P0 | Protocole et mesures de #566 |

---

## 9. Exigences non fonctionnelles

Celles des deux PRD, plus :
- **NF-U1** : un moteur = un pool de navigateurs ; consommation mémoire mesurée et documentée par nombre de workers.
- **NF-U2** : les schémas SQLite (Mode Local) et Postgres (Mode Instance) partagent le même modèle de bundle et de findings ; migration Local → Instance par import de bundles.
- **NF-U3** : toute réponse d'outil qui renvoie un identifiant garantit qu'il est relisible, ou dit pourquoi non (`stored: false`).

---

## 10. Offre

Inchangée sur la structure (hc-09) : paliers, unité = compte client suivi, Confort par défaut, Souveraine sur devis. Lecture avec U-2 et U-3 :
- **Palier gratuit** : Mode Local, plugin socle + plugin(s) de domaine, sans plugin Compte.
- **Paliers payants** : Mode Instance, plugin Compte, parcours agence, page de revue ; domaines ouverts par `Feature`.
- La famille Visibilité est la **première offre vendable** aux agences. [hypothèse] Prix après F-EVAL-3 (inchangé).

---

## 11. Indicateurs

Ceux des deux PRD, plus :
- Taux d'audits **relus avec succès** après enregistrement (cible : 100 %, NF-U3).
- Part des parcours `onboarding` menés jusqu'au rapport, par persona.
- Nombre de visites par audit multi-domaines (cible : une par page, F-CYC-2).

---

## 12. Jalons

| Jalon | Contenu | Porte de sortie |
|---|---|---|
| **J-1 Assainissement** (nouveau, U-5) | F-ASN-1 à 10 | Reproductions B1 à B4 du rapport en échec → en succès ; un seul moteur ; API non exposée par défaut |
| **Socle commun** (avant M1, PRD Compte) | #774/#781 livrent une maquette de revue et une API qui persiste/signe des décisions; la page `/review` reste en démonstration (files factices, soumission désactivée), l'authentification ne distingue pas une action humaine d'un appel agent et le hook `PreToolUse` manque; [#572](https://github.com/hacienda-1/Holo-RGAA/issues/572) interdiction agent de signer et [#573](https://github.com/hacienda-1/Holo-RGAA/issues/573) garde d'approbation des correctifs restent ouvertes; [#574](https://github.com/hacienda-1/Holo-RGAA/issues/574) instance OVH encore ouverte; [#575](https://github.com/hacienda-1/Holo-RGAA/issues/575) évaluation agentique à compléter (rejeu doré #777 livré, Tier 1 SkillEvaluator #738 ouvert) + F-ASN-3 (stockage) + F-PAR-0/1/2 sur l'accessibilité seule | Instance Confort opérationnelle ; parcours onboarding jusqu'au rapport sur un compte doré |
| **M1** (PRD Europe) | Pilote cabinets; revue humaine signée; lint statique seul dans la CI; D9 | Portes #572/#573 passées; premier pilote avec décisions opposables |
| **J0 Visibilité** (remplace l'ouverture de J0a, U-2) | F-CYC-1/2, F-VISD-1/2 (#616 fusionnée mais intégration audit restante ; #611 ouverte), F-PAR-3/4, socle Compte de J0a (portefeuille, catalogue, opportunités, contrôleur) | Un brief Visibilité (a11y + perf) prouvé et chiffré sur chaque compte doré ; la capture réseau seule ne valide pas la porte de sortie |
| **J1** | F-VISD-3/4/5 (#609, #610, #612, #626 ; #746 livré, #742 fusionnée ; SEO déjà suivi par #626) + J0b et J1 du PRD Compte | Inchangée (agences payantes, seuils d'évaluation) ; le croisement #827 dépend encore du domaine #626 |
| **J2 Confiance** | Délivrabilité, sécurité passive, traceurs (glissés depuis J0a) + J2 ESN | Inchangée |
| **J3** | Inchangé | Inchangée |

Aucune date (C-3) : les jalons s'enchaînent par leurs portes ; prd-05 fixe le séquencement.

---

## 13. Risques

| Risque | Effet | Parade |
|---|---|---|
| U-1 casse les skills existants | Régression du pilote M1 | F-CYC-3 (alias une version), SkillEvaluator en CI |
| Le RGESN n'est pas un référentiel opposable (statut non confirmé) | Promesse de conformité intenable | Afficher une maturité, pas un taux (F-CYC-4) ; recherche dédiée |
| Glisser délivrabilité et sécurité passive retarde les ESN | J2 plus tard | Ces domaines n'ont pas besoin d'Obscura : ils peuvent avancer en parallèle si la capacité le permet (prd-05) |
| J-1 sous-estimé | Retard du socle commun | B1 à B4 ont des reproductions et des causes localisées (rapport §1-4) |
| Fuite de secrets par les outils de développement | Clé à faire tourner | F-ASN-6 ; rotation après le débogage du 2026-12-04 |

---

## 14. Décisions différées et gates externes

Les décisions de produit de la Wayfinder principale sont prises. Les sujets ci-dessous sont explicitement différés avec déclencheur et responsable; ils ne sont pas des engagements de M1. Le PRD Europe v3.7 est intermédiaire : sa carte #401 reste ouverte et vise la v4 après #414 (coût/latence), #407 (crédits/marge), #413 (client pilote/contrat) et #567 (offre publique); les validations et reports non-M1 de son §14 restent suivis séparément. Pour Holo Compte, hc-10 (mandat/RGPD) et hc-12 (antériorité de marque) restent ouverts; hc-11 (prototype du brief) dépend de hc-10. Les conditions commerciales de Meta restent à vérifier avant tout connecteur J2. Les portes techniques #572/#573 et #574 restent également ouvertes.

| Sujet | Disposition actuelle | Déclencheur et responsable |
|---|---|---|
| Noms des outils du cycle (Q-U1) | Le PRD nomme les actions par verbes (`capture`, `audit`, `evaluate`, `recommend`, etc.); ne pas imposer un préfixe `holo_` dans la spécification produit. Conserver des adaptateurs de compatibilité au moins jusqu'au pilote M1. | Gel de l'API avant M1; responsable plateforme. |
| Renommage des plugins (Q-U2) | Après M1, conforme à S-3 du PRD Holo Compte. | Après le pilote; responsable plugin/plateforme. |
| RGESN initial (Q-U3) | Pas de promesse de conformité ni de taux; seuls les critères mesurables avec preuve déterministe seront exposés comme maturité. ADR 0008 et #610 restent à compléter/valider avant tout numéro ou référence juridique; #611/#612 restent ouverts (#608 est fermée, #609 reste ouverte). | Avant le premier développement Eco; décision #610 par une personne qualifiée, puis responsable domaine Eco/accessibilité pour #611/#612. |
| Mode Local vers Instance (Q-U4) | Pas de synchronisation automatique en J0. Seul un import/export explicitement déclenché par l'utilisateur est dans le contrat Local/Instance (ADR 0009). | Avant d'annoncer une migration de palier; responsable stockage. |
| Vente directe aux e-commerçants | Différée après validation du canal agence/ESN; aucun prix ni package direct approuvé. | Après la porte commerciale J1; responsables produit et commercial. |
| Packs pays hors France/DE/Benelux | Les 12 packs existants sont une capacité technique, pas une disponibilité commerciale. Aucune vente promise hors France P2 et DE/Benelux P3 avant validation locale et coût de maintenance. | Avant la commercialisation d'un autre pays; responsables produit et accessibilité. |
| RGAA 5 et abonnement | Aucune migration majeure incluse ou tarifée par défaut dans l'abonnement; évaluer le delta au texte officiel et décider avant le renouvellement des contrats concernés. | Publication du texte officiel; responsables produit et juridique. |
| Ara/DINUM | Import/export de fichiers uniquement; pas de test ni écriture sur l'instance publique sans accord écrit. | Accord écrit DINUM; responsable partenariats. |
| Licence et gouvernance | Point de sortie à résoudre : README indique MIT, PRD Europe prévoit Apache-2.0 et aucun fichier `LICENSE` n'est présent. Ne pas publier de nouvelle distribution avec une licence revendiquée avant arbitrage et fichier de licence; formaliser aussi CODEOWNERS/protections de branche. | Avant la prochaine distribution publique; responsables mainteneurs et juridique. |
| Guidage Chrome | M2, via les extensions des fournisseurs; pas d'extension Holo ni d'inscription Holo au Web Store prévue. | Avant M2, après vérification des conditions et disponibilité des fournisseurs; responsable produit. |
| API Meta Ad Library | Pas de connecteur commercial avant lecture et validation des conditions; l'API n'est pas un connecteur sous mandat client. | Avant tout connecteur Meta (J2); responsables intégrations et juridique, recherche hc-05. |
| Mandat et RGPD Holo Compte (hc-10) | Observation passive seulement; aucune action active sur un prospect ou un compte client sans mandat écrit. Faire valider le mandat, le DPA, les bases légales, la conservation et les points EAA/AI Act/CRA ouverts. | Avant J0b et toute action active; juriste/DPO avec produit. Le prototype hc-11 attend cette validation. |
| Nom Annalysa (hc-12) | Pas d'usage public du nom dans le site, les paquets ou les rapports avant recherche de marques INPI/EUIPO/WIPO et avis sur la distinctivité. | Avant toute publication ou distribution sous ce nom; conseil en propriété industrielle et produit. |
| Brief de compte (hc-11) | Ne pas conduire la validation auprès d'agences sur des comptes réels avant mandat validé; le prototype doit utiliser des comptes sous mandat. | Après hc-10, avant d'arrêter le format du brief; responsable produit/recherche. |
| Ordre de priorité Visibilité (Q-U5) | Résolu par U-2 : Visibilité passe avant délivrabilité et sécurité passive; parallèles seulement si capacité disponible. | Décision prise; capacité pilotée par prd-05. |

---

## Annexe A — Rapprochement avec le backlog GitHub (2026-12-04)

### A.1 Issues à créer (constats sans ticket)

| Titre proposé | Constat | Exigence |
|---|---|---|
| fix(obscura): un seul pool de navigateurs par moteur, partagé par l'orchestrateur | B1 (+ B11) | F-ASN-1 |
| fix(mcp): relancer un pool Obscura mort et rendre son bail | B2 | F-ASN-2 |
| feat(mcp): contrat de stockage Local / Instance ; `audit_url` enregistre et relit | B3 | F-ASN-3 |
| fix(igt): dire « non exécutable » quand le focus ne bouge pas | B4 (complète #29) | F-ASN-4 |
| fix(mcp): messages de licence et de configuration qui nomment l'outil et les variables | B5, B6 | F-ASN-5 |
| fix(plugins): un seul plugin déclare le moteur | B8 | F-ASN-7 |
| feat(mcp): outils du cycle avec paramètre `domains` et alias dépréciés | U-1 | F-CYC-1 à 3 |

### A.2 Issues à requalifier

| Issues | Constat | Proposition |
|---|---|---|
| [#51](https://github.com/jamon8888/Holo-RGAA/issues/51) à [#64](https://github.com/jamon8888/Holo-RGAA/issues/64) (Edge Functions, WASM, widget, Oracle VM, `rgaa-server`) | Décrivent une architecture antérieure (Vercel, Oracle). Elle est remplacée par l'instance gérée OVHcloud (DC-9, [#574](https://github.com/jamon8888/Holo-RGAA/issues/574)) et le moteur MCP unique | Fermer en renvoyant vers ce PRD, ou réécrire celles qui gardent un sens (#51 schéma Postgres : déjà livré par `rgaa-storage` ; #63 taxonomie d'erreurs : à reprendre dans F-ASN-5) |
| [#62](https://github.com/jamon8888/Holo-RGAA/issues/62) (paliers Free/Pro 49 $) | Contredit hc-09 (paliers à l'unité « compte client suivi », montants après F-EVAL-3) | Fermer au profit de hc-09 et prd-10 |
| [#86](https://github.com/jamon8888/Holo-RGAA/issues/86), [#159](https://github.com/jamon8888/Holo-RGAA/issues/159) (« réparer rgaa-mcp-http ») | Constaté le 2026-12-04 : `rgaa-mcp-http` répond (`/health`, `tools/list` 18 outils, 401 sans jeton), en service systemd | Vérifier le SSE (`/mcp/events`), puis fermer |
| [#93](https://github.com/jamon8888/Holo-RGAA/issues/93), [#88](https://github.com/jamon8888/Holo-RGAA/issues/88), [#89](https://github.com/jamon8888/Holo-RGAA/issues/89), [#90](https://github.com/jamon8888/Holo-RGAA/issues/90) (mode MCP, `lint_static`, `verify_fix`, `source_map`) | Outils présents dans le serveur. Le 2026-12-04 : `lint_static` testé et fonctionnel, `source_map` refusé par la licence free (B5), `verify_fix` non testé faute d'audit relisible (B3) | Vérifier les critères d'acceptation après F-ASN-3, puis fermer |

### A.3 Livraisons et travaux en cours pour Visibilité/AEO (snapshot 2026-12-11)

| Travail | État | Exigence |
|---|---|---|
| PR [#616](https://github.com/jamon8888/Holo-RGAA/pull/616), capture réseau | Fusionnée ; journal présent dans Obscura, intégration au résultat d'audit encore manquante | F-VISD-1 |
| PR [#615](https://github.com/jamon8888/Holo-RGAA/pull/615), identifiants qualifiés tranche 1 | Fusionnée ; tranche 2 suit toujours l'issue [#609](https://github.com/hacienda-1/Holo-RGAA/issues/609) | F-VISD-3 |
| PR [#746](https://github.com/hacienda-1/Holo-RGAA/pull/746), directives `robots.txt` par robot IA | Fusionnée ; le collecteur et l'auditeur sont raccordés au cycle SEO dans `seo_robots_observations` (#839) | F-VISD-4 |
| Vérification de liens depuis le sitemap (`rgaa-orchestrator/src/sitemap_links.rs`) | Raccordée au cycle SEO par #839 : requêtes HEAD bornées, liens du même hôte, contrôle robots et observations de statut | F-VISD-4 |
| Issues [#611](https://github.com/hacienda-1/Holo-RGAA/issues/611), [#612](https://github.com/hacienda-1/Holo-RGAA/issues/612), [#626](https://github.com/hacienda-1/Holo-RGAA/issues/626) | Ouvertes : performance, RGESN, domaine SEO/AEO | F-VISD-2 à 4 |
| Issue [#827](https://github.com/hacienda-1/Holo-RGAA/issues/827) | Ouverte; import JSON haché et croisement initial sont dans `master` via #839. La PR #907 ajoute règles TOML validées et configuration offre/levier par organisation avec désactivation; CI et validation PostgreSQL restent requises avant clôture. Ses dépendances #746 (robots IA) et #742 (audit de contenu) sont fusionnées | F-VISD-4, recherche |
| Issues [#835](https://github.com/hacienda-1/Holo-RGAA/issues/835), [#836](https://github.com/hacienda-1/Holo-RGAA/issues/836), [#837](https://github.com/hacienda-1/Holo-RGAA/issues/837) | Toujours ouvertes sous #626; leur code est livré dans `master` par la PR #839 fusionnée (`6522d465`) : intégration du domaine, signaux HTML/JSON-LD, lecture `llms.txt` | F-VISD-4 |
| Worktree `SERP` (`jamon8888/SERP`, HEAD `df50ba0a9fceef3efd8c91466f10e394328eef60`, vérifié via Orca le 2026-12-11) | Le worktree est sale: changements locaux non commités dans Core, API/recherche, stockages, connecteurs, opportunités, rapport et plugins, plus les crates non suivis `rgaa-analysis-research`, `rgaa-benchmark` et `rgaa-skill-evaluator`. Un agent OpenCode révise actuellement le PRD. Rien de cet état local n'est compté comme livré sur `master` ou comme livraison AEO. Les PR [#782](https://github.com/hacienda-1/Holo-RGAA/pull/782) (migration) et [#785](https://github.com/hacienda-1/Holo-RGAA/pull/785) (propagation `compte_id`) sont fusionnées dans `master`; les réserves de test et de remplacement de bundle de #785 restent en §5.1 du PRD Holo Compte. #738 est ouverte; aucune livraison SkillEvaluator n'est attribuée au worktree sans fusion vérifiée. | Fondations Compte/Auto Research ; ne ferme pas #626 ni #827 |

Le contrat local et les corps de #626/#836/#837 sont synchronisés : comparaison HTML déterministe champ par champ sans seuil, JSON-LD récursif sans validation Schema.org, lecture de llms.txt bornée à 256 KiB décodés. PR #839 est fusionnée dans `master`; les issues #835–#837 restent ouvertes malgré la présence de leur code dans `master`. Le code local de configuration complète la tranche #827, mais l'issue reste ouverte jusqu'à revue, CI distant, fusion et validation avec une base et des données d'agence.

## 15. Relation avec les autres documents

| Document | Statut après ce PRD |
|---|---|
| [PRD Europe](PRD-holo-rgaa-europe.md) | Reste la référence du socle d'audit et du pilote M1 |
| [PRD Holo Compte](PRD-holo-compte-agences-esn.md) | Reste la référence du Compte et des domaines ; v2.3 reflète `master` @ `430801a9`, dont #782/#785 fusionnées avec les réserves de vérification de #785, marque Q2 tranchée et reporte le connecteur Meta commercial jusqu'à validation des conditions; décrit l'interface de revue comme maquette incomplète; §12 lu avec le §12 de ce document |
| [Domaines cibles](domaines-cibles-et-ameliorations.md) | Source de la famille Visibilité (V1) |
| [Spec onboarding](../superpowers/specs/2026-12-04-onboarding-parcours-agence-design.md) | Mise en œuvre de F-PAR-1 à 3 et d'une partie de F-ASN-3 |
| [Rapport de débogage](../audits/bugs-rgaa-mcp-2026-12-04.md) | Source de §7 et de F-ASN |
| [Wayfinder principale](../wayfinder/map-prd-unique-v3.1.md) | prd-12 a résolu la structure documentaire : ce PRD est normatif, les PRD Europe et Holo Compte sont ses annexes détaillées, et le v3.1 historique est non normatif. Le cadrage de la carte est fermé; ses gates d'exécution restent ouverts dans leurs issues. |

## 16. Journal des révisions

| Version | Date | Changement |
|---|---|---|
| v1 brouillon | 2026-12-04 | Création : cycle commun, famille Visibilité, stockage unique, plugin socle, jalon J-1 tiré du débogage |
| v1.1 brouillon | 2026-12-04 | Rapprochement avec les issues et PR : B4 recausé d'après #29, constats B9 à B11 (#613, #560, #244), F-ASN-9/10, F-PAR-0/5/6 (epics #562 à #566), persona agent de service public, issues des domaines Visibilité (#608 à #612, PR #616), annexe A |
| v1.2 brouillon | 2026-12-11 | Revue ciblée Visibilité/AEO sur `master` @ `811cb0d` et le worker SERP : PR #746 et helpers présents, #626/#827 encore ouvertes, capture réseau #616 fusionnée mais non branchée à l'audit, carte Wayfinder, spec et issues #835–#837 créées, travail en cours distingué du livré |
| v1.3 brouillon | 2026-12-11 | Correction de l'état AEO après recherche des appelants : #746 et le helper sitemap fournissent des briques testées, mais aucun appel de production ne les raccorde au cycle; mise à jour de #626 et liens vers la carte/spec AEO |
| v1.4 brouillon | 2026-12-11 | Contrat AEO précisé : observations de domaine avec complétude, source et preuve, séparées des critères et métriques RGAA; domaines sélectionnables dans l'entrée commune, avec `a11y` par défaut pour préserver les clients existants |
| v1.5 brouillon | 2026-12-11 | Dépendances du socle Compte rapprochées du PRD v2.0 et de GitHub : #782 fusionnée, #785 encore ouverte, #573/#574/#738 toujours ouvertes ; worker SERP terminé mais changements de son worktree non fusionnés exclus de l'état livré |
| v1.6 brouillon | 2026-12-11 | Snapshot avancé à `master` @ `430801a9` et PRD Holo Compte v2.1 : #785 fusionnée pour DC-12, avec les réserves de vérification explicitées; #573/#574/#738 restent ouvertes. Le statut du worktree SERP est vérifié séparément des livraisons. |
| v1.7 brouillon | 2026-12-11 | Revue du parcours de décision sur le code de `master` @ `430801a9` : l'API signe une `ReviewDecision`, mais `/review` reste une maquette à soumission désactivée; l'authentification ne distingue pas une action humaine d'un appel agent, et le hook `PreToolUse` requis par V-6 manque. Alignement avec Holo Compte v2.2. |
| v1.8 brouillon | 2026-12-11 | Séquencement PRD-05 : revue humaine signée incluse dans le pilote M1; lint statique seul en CI M1; D5/CI avec IA en M2; calibration 19→106 retirée selon D7/F-LLM-9; portes #572/#573 préalables; décisions différées avec responsables/déclencheurs en §14; ADR 0010 pour la frontière de confiance de la revue signée. |
| v1.9 brouillon | 2026-12-11 | Audit séquentiel des annexes : précise que le PRD Europe v3.6 reste intermédiaire jusqu'à la v4 de #401 (#414/#407/#413/#567), que hc-10/hc-12 restent ouvertes et que hc-11 en dépend; Q2 Holo Compte marquée tranchée d'après hc-07, en conservant les portes d'implémentation #572/#573. |
| v2.0 brouillon | 2026-12-11 | Aligne le PRD chapeau sur Holo Compte v2.3; consigne le report du connecteur commercial Meta jusqu'à validation des conditions, avant tout travail J2. |
| v2.1 brouillon | 2026-12-11 | Rend explicites en §14 les déclencheurs et responsables des gates Holo Compte hc-10 à hc-12 : mandat/RGPD avant J0b, clearance de marque avant usage public, et prototype du brief après validation du mandat; qualifie l'état SERP de dernier snapshot observé à revérifier auprès d'Orca; relie le gate RGESN à l'ADR 0008 et aux issues #610–#612. |
| v2.2 brouillon | 2026-12-11 | Aligne les références sur PRD Europe v3.7; distingue dans §14 les quatre tickets qui bloquent sa v4 des validations pré-pilote et sujets différés; consigne le nouveau HEAD `master` @ `e59a6c7b` (#838), sans changement de code applicatif. |
| v2.3 brouillon | 2026-12-11 | Aligne §15 avec la résolution prd-12 de la Wayfinder principale; marque le v3.1 historique comme non normatif; consigne dans l'état AEO la divergence entre la règle locale sans seuil agrégé et le texte distant de #626, dont la correction est refusée par l'intégration GitHub. |
| v2.4 brouillon | 2026-12-11 | Revérifie le worktree SERP dans Orca : inventorie les modifications locales et les trois crates non suivis; note qu'un agent OpenCode est en cours de revue PRD. Aucun changement local non fusionné n'est déclaré livré sur `master` ou comme tranche AEO. |
| v2.5 brouillon | 2026-12-12 | Revalide `master` à `e59a6c7b`, les issues AEO #626/#827/#835–#837 et les worktrees Orca; les trois tranches AEO restent ouvertes, avec critères d'acceptation non cochés. |
| v2.6 brouillon | 2026-12-12 | Synchronise les contrats détaillés de #626/#836/#837 avec la carte et la spec locales après accès d'édition via `gh`; clarifie que #827 attend à la fois les preuves SEO et l'export GSC haché. Les issues restent ouvertes et aucune implémentation AEO n'est déclarée livrée. |
| v2.8 brouillon | 2026-12-14 | Vérifie la fusion de #839 (`6522d465`), l'état ouvert de #867 (`d7f38130`) et le CI; distingue le code #835–#837 dans `master`, les issues toujours ouvertes et les changements #827 encore locaux. Met à jour les tests ciblés AEO (294 passés, 8 ignorés) et l'absence de `DATABASE_URL`. |
| v2.9 brouillon | 2026-12-14 | Réconcilie l'état des contrôles SkillEvaluator, l'intégration robots/sitemap livrée par #839 et les changements AEO désormais soumis dans la PR #907; consigne les limites de validation CI/PostgreSQL. |
