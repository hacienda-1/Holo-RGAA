# PRD RGAA Consultant Suite — v3.1 : revue, recalage sur le code, correctifs business

| | |
|---|---|
| **Statut** | Archive historique, non normative. La référence actuelle est le [PRD plateforme v2.6](PRD-holo-plateforme.md), complété par le [PRD Europe v3.7](PRD-holo-rgaa-europe.md), le [PRD Holo Compte v2.3](PRD-holo-compte-agences-esn.md) et la [Wayfinder principale](../wayfinder/map-prd-unique-v3.1.md). |
| **Porte sur** | Revue du `PRD-RGAA-Consultant-Suite-v3.md` (zip `RGAA-Consultant-Suite-package-v3`, 23/11/2026). Les corrections et recommandations ci-dessous documentent l'analyse historique ; elles ne remplacent pas les décisions actuelles des documents de référence. |
| **État du code vérifié** | HEAD `9270435` (24/11/2026), 144 commits après `730c7aa` |
| **Méthode** | Lecture du PRD (parties 0, B, §1-7, §11-16, annexe G), `grep` sur le dépôt, relance de `modele_projection.py` avec variantes. Pas de CI exécutée, faits externes non revérifiés |

> **Rapprochement code ultérieur :** le tableau ci-dessous est le snapshot historique du 24/11/2026, pas l'état courant. Voir l'addendum daté après les limites de revue.

## 1. Recalage sur le code (remplace le lot A et l'annexe B du v3)

| Affirmation v3 | État à HEAD | Action |
|---|---|---|
| A1 : pile #485→#489 à fusionner, CI rouge | **Fusionnée** | Vérifier que `master` est vert (CA-16) ; retirer le lot A1 |
| A3 : garder #484 ou #497 ; un seul de #390/#395/#398 | **Tous fusionnés** | Décider quoi supprimer *dans le code* (doublons), pas quelles PR fermer |
| G.1 #3 / E4 : port CDP fixe 9222 | **Corrigé** (`with_ephemeral_port()`, `pipeline.rs:715,812`) | Garder le test de non-régression, fermer E4 |
| CORS ouvert (`rgaa-api`) | **Corrigé** : fermé par défaut, `RGAA_API_CORS_ORIGINS` (`lib.rs:211-226`) | Fermer cette partie de A2 |
| `rgaa-api` écoute `0.0.0.0:3000` | **Toujours vrai** (`main.rs:98`) | A2 reste ouvert |
| `/audit` sans authentification, sans filtre d'IP privées | **Probablement vrai** : routes `/audit` (`lib.rs:275-276`) hors des couches d'auth ; aucun filtre trouvé | A2 reste bloquant avant pilote ; à confirmer par test CA-14 |
| `.mcp.json` déclare `rgaa-api` comme serveur MCP | **Toujours vrai** (`plugins/rgaa-consultant/.mcp.json:8`) | A2 |
| Le pipeline écrit `verified_status` | **Toujours vrai** (`merge.rs:176`, `pipeline.rs:509,583,1645`) | B1/B2 inchangés, c'est le risque n°1 |
| Pas de `LICENSE`, pas de `CODEOWNERS` | **Toujours vrai** | F1, A4 |
| « 19 crates » | **30 crates** | Mettre à jour A3/§15 |
| `rgaa-license` absent du PRD | Crate présente : tiers, gate, middleware, usage | **L'intégrer au PRD** : c'est le support technique de B.5/Q6 |
| `CLAUDE.md` périmé (G.14) | Toujours vrai (crates « vides ») | Réécrire |

## 2. Deux PRD « v3 » à réconcilier

Cette section conserve l'analyse de l'époque. Les divergences décrites ci-dessous ont depuis été arbitrées dans les PRD de référence et la Wayfinder principale ; elles ne sont plus à trancher par ADR avant développement. Se reporter à ces documents pour les décisions applicables.

`docs/strategy/PRD-holo-rgaa-europe.md` (20/11) et le v3 du zip (23/11) divergeaient. Recommandations formulées lors de la revue historique :

| Sujet | PRD dépôt | PRD zip v3 | Recommandation |
|---|---|---|---|
| Offres | Souveraine / Confort | Communauté, Consultant, Cabinet, Agence, Entreprise, Sur site… | Une offre de tête (Q14) ; reprendre Souveraine/Confort comme *modes* |
| Crédits | Plafond dur (D3) | « Jamais d'interruption faute de crédit » | Plafond dur **avec** dépassement facturé à l'avance ; jamais de coupure en cours d'audit |
| Action GitHub du pilote | Lint statique seul (#412) | CI avec IA, 50 pages/mois | **Le pilote livre le lint statique** ; la CI IA est M2. Sinon l'offre Agence promet ce qui n'existe pas |
| Verdict IA côté agent | Retiré de la réponse MCP pour les tests Assistés (#410) | « Agent aveugle » | Même chose : appliquer #410 comme mécanisme de l'agent aveugle |
| Pilote | `managed`, VM dédiée par client (OVH) | Multi-offres | Garder la VM dédiée |

## 3. Business : ce qui doit changer

### 3.1 Diagnostic initial du scénario v3

Résultats du modèle du zip, relancé (hypothèses inchangées sauf mention) :

| Variante | ARR 2029 | EBITDA 2029 | Point bas de trésorerie |
|---|---|---|---|
| Central (v3) | 2 396 k€ | −91 k€ | −826 k€ |
| **Q14 appliquée** (sans Cabinet ni Sur site) | 1 979 k€ | −345 k€ | **−1 154 k€** |
| Idem sans e-commerçants directs | 1 711 k€ | −487 k€ | −1 332 k€ |
| **Agences seules** | 1 289 k€ | −769 k€ | **−1 765 k€** |
| Agences ×0,5, reste central | 1 752 k€ | −459 k€ | −1 310 k€ |
| Consultants ×0,4 | 2 143 k€ | −264 k€ | −1 049 k€ |
| Coûts directs ×2,2 (CI non optimisée) | 2 396 k€ | −381 k€ | −1 200 k€ |
| Lancement avec 5 mois en 2027 | 2 396 k€ | −91 k€ | −857 k€ |
| CIR encaissé à N+1 | — | — | −917 k€ (2029) |

La décision ultérieure de conserver cabinets et public actifs rend la variante « Q14 appliquée » historique : les corrections retenues figurent en §3.1.1.

### 3.1.1 Scénario de référence retenu (ticket prd-07)

Le central v3 est conservé, avec cabinets et secteur public actifs. Il intègre désormais l'attrition (agences 10 %, cabinets 15 %, consultants 30 %, sur site 0 %), un lancement commercial T3 2027, 38 clients fin 2027, et 100 consultants maximum en 2029. Le CIR est calculé à 30 % du personnel R&D salarié × 1,4, avec 80 % du temps des développeurs et de la direction technique retenu, puis encaissé en N+1 ; expert RGAA et étiquetage sont exclus.

| Scénario | CA 2027 / 2028 / 2029 (k€) | EBITDA 2027 / 2028 / 2029 (k€) | Point bas de trésorerie (k€) |
|---|---:|---:|---:|
| Prudent | 52 / 415 / 1 036 | −581 / −728 / −755 | −1 856 |
| **Central** | 75 / 702 / 1 741 | −569 / −536 / −240 | **−1 138** |
| Ambitieux | 126 / 1 117 / 2 777 | −543 / −252 / +516 | −704 |
| Agences seules (stress) | 38 / 399 / 1 011 | −589 / −746 / −776 | −1 903 |

Le besoin de financement de référence est donc **1,14 M€**, pas 0,8–1,1 M€. Ces chiffres dépendent encore d'une part R&D de 80 % et d'un effectif inchangé entre scénarios ; ils doivent être validés avant une décision de financement.

### 3.2 Hypothèses maîtresses non testées, à ne plus présenter comme preuves

| Hypothèse | Où le v3 la présente | Statut réel |
|---|---|---|
| L'agence revend 150–250 €/site/mois | B.4 « preuve » | Hypothèse n°2 (B.14). Marge d'agence 33–63 k€ **hors coût de remédiation** |
| Coût d'un audit 2,69 € | B.6 | Calcul sur tarifs ; mesure du dépôt : ≈ 0,13 $/page en `low`, partielle |
| CI optimisée ≤ 62 €/site/an | B.10 « condition de rentabilité n°1 » | Non livrée. Sans elle : marge Agence 50 de 13 % (cas haut) |
| Qualité Mistral/GLM | B.7.3 | Non mesurée ; Claude Opus est le seul juge mesuré (92 %, 15 % de faux « pertinent ») |
| « IA hébergée en Europe » | B.1 | Q4 documentée dans prd-01 : l'endpoint UE borne l'inférence, pas le plan de contrôle ni tous les flux; disponibilité GLM 5.3 UE non confirmée. Le PRD Europe v3.3 retire la promesse générale. |

## 4. Produit et planning : correctifs

1. **Jalons §13.2.** D4 (banc de qualité) et D5 (CI optimisée) sont prérequis commerciaux (Q11, B.12) mais ne figurent dans aucun jalon. Les placer : **D4 en M0** (il conditionne Q12 et le message souveraineté), **D5 en M1** si la CI IA est dans le pilote, sinon M2.
2. **M1 surchargé.** Pour 2 développeurs et 0,75 expert : page de revue authentifiée, `ReviewEvent` signés, C1, C3-C6, E1, E2, F2 (Voxtral), calibration 19→106 (30 k€), SkillEvaluator. Couper : F2 (Voxtral) et SkillEvaluator Tier 3 passent en M2.
3. **B3 : signature obligatoire.** Remplacer « hook `PreToolUse` **ou** signature » par « signature par clé hors de portée de l'agent **et** hook ». Le hook seul est contournable (l'agent a Bash et peut écrire le bundle).
4. **Validation par lot (§3.3).** Ajouter : contrôle par échantillon aléatoire (p. ex. 10 % des critères du lot revus unitairement) et plafond de la part de décisions par lot dans un audit déclaré. Réservée aux critères calibrés : 12 déterministes seulement aujourd'hui, donc la cible « revue ≤ 2 h » n'est pas mesurable avant M0.
5. **Structure du document.** Séparer en trois fichiers (business, produit, annexes) ; unifier Q1–Q14 dans un seul tableau avec échéances cohérentes (§0.4 et §16 divergent) ; dater chaque PRD du commit qu'il décrit.

## 5. Ordre d'exécution

1. Remplacer le lot A et l'annexe B par le §1 ci-dessus (une demi-journée).
2. ADR pour chaque ligne du §2.
3. Mettre le modèle de projection à jour (§3.1) et régénérer B.9/B.10.
4. Replacer D4/D5 dans les jalons.
5. Passer B3 en « signature obligatoire ».
6. Fermer A2 dans le code avant tout pilote : écoute `127.0.0.1` par défaut, auth ou retrait de `/audit`, filtre d'IP privées, retrait de `rgaa-api` du `.mcp.json`.

## Limites de cette revue

Annexes E et F, §8-10 et la contre-revue v2 non relues. Faits externes (Carrefour, FEVAD, seuil de 60 k€, tarifs et modèles Mistral/GLM) non vérifiés. Les constats sur le code viennent de `grep` à HEAD, sans exécution.

## Addendum — rapprochement avec master `811cb0d` (2026-12-11)

Vérification documentaire du code indexé à `master` après les changements intervenus depuis le snapshot du 24/11. Aucun test ni CI n'a été exécuté pour cet addendum.

Le dernier snapshot de code décrit ici reste historique. Au 2026-12-11, `master` est à `e59a6c7b` (#838), dont le seul changement depuis le snapshot applicatif est le script smoke MCP ; les PRD normatifs indiqués en tête portent l'état produit courant.

| Constat historique | État courant vérifié | Conséquence pour le PRD / la Wayfinder |
|---|---|---|
| `rgaa-api` écoute `0.0.0.0:3000` par défaut | `LISTEN_ADDR` vaut `127.0.0.1:3000` par défaut (`rgaa-api/src/main.rs`) ; une surcharge explicite reste possible | Fermer ce point de A2 ; évaluer la configuration de déploiement séparément. |
| `/audit` et `/audit/:id` sans authentification | Les routes legacy ont `auth_middleware` (`rgaa-api/src/lib.rs`) | Fermer le point d'accès anonyme de A2. |
| Pas de filtre SSRF sur audit et batch | `run_audit` et chaque URL de batch appellent `validate_audit_url`; le validateur accepte HTTP(S), refuse les identifiants intégrés et délègue le contrôle de destination à `final_url_is_public` (`routes.rs`, `batch.rs`, `rgaa-orchestrator/src/egress.rs`) | Le contrôle des destinations non publiques est livré au niveau du code. Le comportement face aux redirections et aux changements DNS n'a pas été vérifié en exécution ici. |
| `.mcp.json` déclare `rgaa-api` | `plugins/rgaa-consultant/.mcp.json` ne déclare que `rgaa-mcp` en stdio | Retirer cette action de A2 ; les références de connecteur à l'API comme option de déploiement sont distinctes. |
| Le pipeline écrit `verified_status` (risque n°1) | Le champ est décrit comme statut vérifié et une estimation modèle seule ne le remplit pas (`rgaa-core/src/types.rs`). `merge_candidates` le renseigne pour les gagnants déterministes `axe-core`, `gap-fix`, `manual`; la revue humaine l'écrit aussi. | L'ancien constat ne prouve pas un défaut. Conserver la distinction entre verdict déterministe, estimation IA et revue humaine dans B1/B2; arbitrer toute exigence métier restante au ticket concerné. |
| « 19/30 crates », absence de `rgaa-license` | La carte de code actuelle annonce 52 crates; `rgaa-license` est présent et utilisé | Actualiser les nombres seulement dans les documents de référence encore actifs; ne pas réécrire les chiffres historiques du rapport. |
| Pas de `LICENSE`, pas de `CODEOWNERS` | Aucun fichier racine correspondant n'apparaît dans l'index de fichiers suivi | À confirmer par inventaire du dépôt avant de transformer en action de gouvernance; ce point n'a pas été vérifié sur GitHub. |

Le ticket prd-04 et la carte principale ont été mis à jour pour refléter ce rapprochement sans effacer leur historique. Les autres limites listées ci-dessus restent ouvertes : cette revue n'a pas repris l'ensemble du PRD du zip, ses annexes, les hypothèses externes ni les décisions produit encore en frontier.

### Vérification du scénario financier v3.1

`python3 -I docs/wayfinder/research/prd-07-modele-v31.py` reproduit les montants centraux et les scénarios du tableau §3.1.1 : CA central 75/702/1 741 k€, EBITDA −569/−536/−240 k€, point bas −1 138 k€ ; agences seules −1 903 k€. Le script v3.1 applique le lancement sur six mois, le CIR à 80 % du temps développeurs/direction technique avec forfait 40 %, et son encaissement N+1. Le script `modele_projection_v3.py` reste le modèle source historique ; c'est le wrapper v3.1 qui fait foi pour le scénario recalé. Les paramètres commerciaux et la part R&D restent des hypothèses, pas des mesures validées.
