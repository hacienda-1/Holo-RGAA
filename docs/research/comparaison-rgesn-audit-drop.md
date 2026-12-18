# Comparaison — drop `rgesn-audit-main` vs notre implémentation RGESN

> Source comparée : `.orca/drops/rgesn-audit-main.zip` (instantané du 2026-12-08, 145 fichiers).
> Notre état : PR [#966](https://github.com/hacienda-1/Holo-RGAA/pull/966) (RGESN v1 : référentiel 2024 en données,
> 1 contrôle, 77 critères « à revoir », ADR 0008 accepté). Ce document est une analyse ; aucun code TypeScript
> n'a été repris tel quel, seules les **données vérifiées** et les idées de modélisation ont été transposées.
>
> **État d'intégration (2026-12-17)** : P0, P1 et P2 réalisés dans la PR #966.
> - P0 : fichiers `rgesn-2024.json` et `rgesn-mapping.json` vendus avec empreintes SHA-256 vérifiées,
>   types Rust `ReferentielOfficiel` / `MappingRgesn`, module `declaration.rs` (YAML `reponses` +
>   `confirmations`, proposition → établi, réponses échues), rapport au niveau exigence (84 exigences, rév. 4,
>   78 critères couverts, `a_decouper` vide).
> - P1 : cinq contrôles (`perf.structure`, `compression-texte@1`, `polices-limitees@1`,
>   `formats-images@1`, `ressources-statiques@1`) déclarés dans `controles.toml` avec `reads`, `motifs`
>   stables et `etablit_conformite` ; `content-encoding` ajouté à la capture Obscura ; seuils 4.8 cités
>   dans la fiche (2 polices / 4 variantes ou 400 Ko).
> - P2 : `preuve.rs` (masquage avant empreinte, empreinte canonique + clé de comparaison),
>   `rapport_markdown.rs` (78 critères, remédiation par motif), jeu témoin local `tests/witness/`
>   (capture + attendus, sans réseau ni secret).
>
> **Mise à jour 2026-12-18 (après relecture)** : mapping passé en rév. 4 (84 exigences, 78 critères —
> 1.3 ne porte plus qu'une exigence, le contact public, seule validation prévue par la fiche ; le
> nom du référent est conservé comme citation du moyen de test) ; tables 5.3 et 5.4 du JSON fiché
> réalignées cellule par cellule sur le PDF officiel (SHA-256 vérifié) ; la déclaration porte
> l'empreinte canonique reprise dans le rapport avec la date d'évaluation, et peut être scopée
> `service: <domaine>` (une déclaration posée pour un autre service est sans effet) ; les contrôles
> 6.3/4.8 concluent sur mesure complète, les autres n'établissent rien seuls ; la parité tool_names/dispatch côté HTTP est garantie par un test de contrat (every_advertised_tool_has_a_dispatch_arm).
>
> **Audit complet côté CLI (2026-12-18)** : `rgaa rgesn audit --url <adresse>` ouvre la page
> avec Obscura (au lieu de Playwright), garde un jeu de preuves, une évaluation JSON et un
> rapport Markdown dans `.rgesn-audit/`, puis affiche une ligne par critère jugé (inspiré des
> trois commandes `audit` / `replay` / `web` du drop). `rgaa rgesn replay --set <jeu>` rejoue le
> jeu hors ligne ; `--capture` reste disponible pour une capture déjà collectée. La commande
> `web` du drop (serveur local) n'est pas reprise : le CLI et le MCP couvrent déjà les usages.
>
> **Complément 2026-12-18 (plan de complétude)** : les 4 contrôles déjà déclarés dans le
> mapping (`ipv6@1`, `https@1`, `tls-1-3@1`, `cache-nouvel-acces@1`) sont implémentés. Leur
> observabilité est honnête : HTTPS conclut sur le scheme, IPv6 et TLS 1.3 ne concluent que sur
> une preuve collectée, la réutilisation du cache n'est pas observable sous Obscura 0.2.4.
> `controles.toml` passe donc à 7 contrôles (7 critères servis, 71 « à revoir »). Le drop reste
> plus large sur la couverture, nous restons plus stricts sur la véracité des verdicts.
>
> **Aucun score n'a été ajouté** — les éléments « ne pas reprendre » ci-dessous restent écartés.

## 1. Ce qu'est le drop

Un produit TypeScript/Node autonome (`rgesn-audit`), avec Chromium/Playwright, qui **juge 4 critères sur 78**
(1.3 référent identifié, 3.3 protocoles, 6.2 cache, 6.3 compression) et liste les 74 autres avec l'état
`non évalué`. Le cœur est beaucoup plus élaboré que notre v1 sur trois axes :

- **données du référentiel** : `docs/rgesn/rgesn-2024.json` (279 Ko) contient les 78 fiches complètes
  (sections structurées objectif / mise en œuvre / moyen de test / pour aller plus loin) et les **SHA-256 du PDF et
  du XLSX officiels** ; un pipeline TypeScript (`scripts/referential/*`, avec tests) régénère et vérifie ces données ;
- **mapping exigences** : `docs/rgesn-mapping.json` (rév. 2) découpe les critères en exigences avec **citations
  exactes des fiches**, `nature: mesure | configuration | declaration`, `profils`, `maille: service | etape`,
  `seuils` (`cite` / `declare` / `interprete`) et `checks: "id@revision"` ;
- **moteur de preuves** : `src/evidence/*` (identité par contenu, canonisation, masquage avant première écriture,
  rejeu pur), `src/engine/*` (exigences, verdicts `établi` vs `proposé`, confirmation signée avec expiration),
  `src/declaration/yaml.ts` (fichier `ecoconception.yaml` rempli par l'équipe), `src/checks/*` (5 contrôles),
  `src/report/markdown.ts`, `src/journey/*` (parcours scriptés), `witness/` (application témoin à défauts connus).

`docs/tri-des-criteres.md` classe les 78 critères par source de preuve : **13 entièrement sur la page**,
28 en partie, **37 sans rien à observer sur la page** ; source principale : page 33 / déclaration 37 / projet 8.

## 2. Tableau comparatif

| Axe | Notre implémentation (PR #966) | Drop `rgesn-audit` | Écart |
|---|---|---|---|
| Référentiel | 78 critères, titre + priorité + difficulté + cible + métiers, provenance URL+date | 78 fiches complètes en blocs structurés + SHA-256 des sources PDF/XLSX + pipeline de régénération testé | **Important** : nos données sont plus pauvres et non reproductibles (parse Ponctuel d'un webfetch) |
| Unité d'évaluation | Critère (78 verdicts) | Exigence (`6.3/compression-texte`), puis critère = pire exigence | **Important** : on ne peut pas dire « 6.2 mesuré mais déclaration manquante » chez nous |
| Preuves | `EvidenceRef {kind, hash, location}`, empreinte SHA-256 | Preuve atomique immuable, double identité (contenu / comparaison), canonisation, **masquage avant écriture**, rejeu pur | Moyen : utiles pour la confidentialité client et la reproductibilité |
| Déclaration équipe | Aucune entrée déclarative ; 77 critères « à revoir » | `ecoconception.yaml` : réponses + confirmation, expiration, `proposé` vs `établi` | **Important** : 37 critères dépendent surtout de la déclaration |
| Verdicts | `CriterionStatus` (Pass/Fail/NotApplicable/NeedsReview/NotTested/Error) | `état` (non_evalue / a_confirmer / evalue / erreur) + `verdict` + `verdict_propose` + `provenance` + motifs stables | Moyen : notre `ReviewEvent`/`verified_status` couvre l'humain mais pas la proposition |
| Contrôles | 1 : poids/requêtes (`rgesn:6.1`, assisté) | 5 : compression texte, cache nouvel accès, HTTPS, TLS 1.3, IPv6 ; 4 critères jugés | Moyen : 4.8/5.1/6.1/6.7 sont mesurables avec nos requêtes déjà collectées |
| Seuils | `seuils.toml` vide, fourni par l'agence ; verdict plafonné | `seuils` typés dans le mapping : `cite` (extrait de fiche), `declare`, `interprete` | Moyen : la typologie des seuils est meilleure que notre fichier unique |
| Motifs | `justification: String` libre | `Motif { code, sujet }` : codes stables (`texte_non_compresse`…) | Faible/moyen : meilleur pour le diff et les rapports |
| Score | **Aucun score** (décision ADR 0008) | `score` calculé (poids Prioritaire 1.5 / Recommandé 1.25 / Modéré 1) | Nous sommes plus stricts ; leur score sur 4/78 critères est trompeur — **ne pas reprendre** |
| Rapport | `RapportRgesn` JSON (78 statuts) | Markdown par exigence, avec preuves, motifs, remédiation | Moyen : à prévoir côté `rgaa-report` |
| Substrat navigateur | Obscura (CDP, binaire épinglé), moteur Rust déjà intégré au RGAA | Playwright/Chromium, produit séparé | **Ne pas reprendre** : pas de second navigateur |
| Juridique | ADR 0008 accepté, sources Légifrance, statut volontaire tranché | Pas d'analyse REEN/obligation dans les ADR consultés | Notre ADR est plus solide — **ne pas reprendre** |

## 3. Ce qui est intéressant à reprendre (shortlist priorisée)

### P0 — 1. Données du référentiel + empreintes sources

Adopter le `rgesn-2024.json` du drop (ou régénérer équivalent) à la place de notre `referentiel.json` issu d'un
webfetch : sections complètes des fiches, `applicable_a_tous`, `note_7`, pages, et surtout **SHA-256 du PDF et du
XLSX officiels**. Étendre `CritereReferentiel` avec `sections` (blocs typés) et déplacer la provenance vers des
`sources [{ fichier, sha256 }]`. Bénéfice : le jeu de données devient auditable et reproductible, pas une capture.

### P0 — 2. Mapping exigences en données

Importer `docs/rgesn-mapping.json` (rév. 2) dans `rgaa-core/data/rgesn-2024/` : chaque exigence porte ses
citations exactes dans la fiche, sa `nature` (mesure / configuration / déclaration), ses seuils typés et ses
contrôles. Remplacer notre `controles.toml` minimal (1 contrôle → 1 critère) par ce modèle :

- `rgesn:6.1` passe de « critère entier » à `6.1/poids-et-requetes` (mesure) + `6.1/limites-fixees` (déclaration) ;
- les 37 critères « déclaration » deviennent des exigences avec nature `declaration` au lieu d'un « à revoir » uniforme ;
- les `checks: "id@revision"` rendent le lien contrôle ↔ exigence versionné (notre `controles.toml` n'a pas de révision).

### P0 — 3. Ingestion des déclarations + propositions à confirmer

Un petit `rgaa-audit-rgesn-declaration` : lit un fichier d'équipe (équivalent `ecoconception.yaml` : `exigence`,
`decision`, `justification`, `par`, `le`, `expire_le`), produit une preuve `declaration`, et transforme
`NeedsReview` en « à confirmer (proposé: …) » puis en verdict **établi** après confirmation signée (notre
`ReviewEvent` + `verified_status` fournit déjà la confirmation ; il manque l'entrée déclarative et la notion
`proposé`). Bénéfice : 37 critères sortent de l'ornière « à revoir » sans inventer de mesure.

### P1 — 4. Contrôles suivants, avec le tri du drop

Le drop montre que **4.8** (polices), **5.1** (formats d'image), **6.1** (poids/requêtes — déjà chez nous) et
**6.7** (ressources statiques sur un même domaine) sont jugeables avec les champs que `NetworkCapture` porte déjà
(`resource_type`, `content-type`, URL/hôte). Ajouter ces 3 contrôles + `compression-texte` (en-tête
`Content-Encoding`) porte la couverture réelle de 1 à ~5 critères. Reprendre la convention `reads` (types de preuve
lus) et `motifs` (codes stables) de `CheckDefinition` dans notre `controles.toml`.

### P1 — 5. Canonisation / masquage des preuves

Reprendre le principe (pas le code TS) : **masquer avant la première écriture** selon le schéma du type de preuve,
et séparer identité par contenu (immuable) / clé de comparaison (stable). Notre `EvidenceRef` a un hash mais pas de
masquage : un rapport client peut embarquer des secrets capturés. À rapprocher de notre travail sur les clés API
(`tracing` redaction).

### P2 — 6. Codes de motif stables

Remplacer progressivement les `justification: String` libres par `Motif { code, sujet }` (ex. `texte_non_compresse`)
dans les contrôles RGESN, en gardant la chaîne lisible pour le rapport. Meilleur diff de rapports, agrégation des
défauts, et cohérence avec le RGAA (`violations[].rule_id`).

### P2 — 7. Jeu témoin + rejeu

Le `witness/` du drop (application avec défauts connus) et ses `test/sets/*.jsonl` permettent un audit de bout en
bout reproductible. Notre v1 teste avec des captures synthétiques ; un jeu témoin local (sans réseau, sans secret)
donnerait la même garantie pour #612 AC « audit complet sur le corpus local en CI ».

### P2 — 8. Rapport Markdown par exigence

Notre `RapportRgesn` ne sort que du JSON. Le format Markdown du drop (état de chaque exigence, preuves, motifs,
remédiation) est directement branchable côté `rgaa-report`, avec la contrainte de notre ADR : **aucun score**.

## 4. Ce que je ne reprendrais pas

- **Le score pondéré** (1.5/1.25/1) : notre ADR 0008 interdit tout score RGESN tant que la couverture ne le porte
  pas ; un score calculé sur 4 exigences est une affirmation trompeuse — le drop le calcule malgré tout, c'est son
  point faible, pas un modèle.
- **La stack TS/Playwright séparée** : nous avons déjà un moteur Rust et un substrat CDP épinglé (Obscura). Deux
  navigateurs et deux moteurs de preuves seraient une duplication coûteuse.
- **Leur absence d'ancrage juridique** : l'ADR 0008 (art. 25 loi REEN, statut volontaire, déclaration = prévalence)
  est plus solide que les ADR du drop, centrés sur le moteur.
- **`poppler` / détails d'extraction TS** : utiles si l'on veut reproduire leur chaîne, mais l'essentiel est le
  résultat vérifié (SHA-256), pas l'outil.

## 5. Recommandation

1. **PR suivante (P0)** : données enrichies + mapping exigences + déclaration — c'est ce qui transforme notre
   « 78 statuts dont 77 à revoir » en audit réellement exploitable, sans inventer de mesure.
2. **PR d'après (P1)** : 4.8 / 5.1 / 6.7 / compression + codes de motif stables, en réutilisant `NetworkCapture`.
3. **Ensuite (P2)** : masquage/canonisation des preuves, jeu témoin, rapport Markdown — à arbitrer avec le RGAA
   (ces briques profitent aux deux référentiels).

Les changements de cette PR #966 restent valables : le mapping et la déclaration s'ajoutent au `RgesnCatalog` et au
`controles.toml`, ils ne les remplacent pas.
