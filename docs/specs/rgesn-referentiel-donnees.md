# RGESN — contrat de dépôt des données (ticket #612, bloqué par #610)

> Ce que ce document **décrit** est prêt ; ce qu'il **décrit d'avance** n'existe pas encore.
> Conformément à l'[ADR 0008](../adr/0008-statut-et-perimetre-du-rgesn.md), aucun identifiant
> `rgesn:X.Y`, aucune référence légale et aucun numéro de critère n'est écrit dans le dépôt tant
> que l'ADR n'est pas accepté. Cette page fixe la forme du dépôt pour que l'acceptation de #610
> déclenche une opération mécanique, pas un chantier.

## Ce qui est déjà en place

- `QualifiedId` qualifie les identifiants par référentiel (`rgaa:` nu sur le wire, préfixe
  inconnu rejeté) — ticket #609. `rgesn` est enregistré dans `KNOWN_REFERENTIALS`
  (`rgaa-core/src/qualified_id.rs`).
- `rgaa-core/src/referentiel.rs` : chargeur générique, invariants (unicité, syntaxe, préfixe
  séparé du statut « connu »), testé contre un référentiel synthétique `refx:`.
- **ADR 0008 accepté le 2026-12-17** : données vendues et chargées —
  - `data/rgesn-2024/referentiel.json` : catalogue normalisé (78 critères) utilisé par `RgesnCatalog` ;
  - `data/rgesn-2024/rgesn-2024.json` : 78 **fiches officielles** (sections, pages, métiers,
    SHA-256 du PDF et du XLSX) — source de vérité vérifiée ;
  - `data/rgesn-2024/rgesn-mapping.json` : mapping rév. **4** — **84 exigences citées mot pour mot
    dans les fiches, 78/78 critères couverts, `a_decouper` vide**. Les natures suivent le tri du
    drop `rgesn-audit-main` (`docs/tri-des-criteres.md`) : mesure / configuration / déclaration.
    1.3 ne porte que la validation officielle (contact public) ; 6.1 porte deux exigences (budget
    déclaré **et** respect mesuré) ; les contrôles cités sont enregistrés dans `checks.rs`.
  - `rgaa-core/src/rgesn_donnees.rs` porte les types et un test de cohérence entre les deux jeux.
- `rgaa-audit-rgesn/src/declaration.rs` : déclaration d'équipe (YAML `reponses` / `confirmations`,
  même vocabulaire que `rgesn-audit`), proposition « à confirmer » puis verdict établi après
  confirmation signée ; réponse échue proposée seulement. `RapportRgesn::auditer_avec` agrège le
  verdict du critère à partir de ses exigences, **sans calculer de score**.
- Le pipeline d'analyse porte déjà les niveaux de contrôle : `AnalysisPlugin::tests()` +
  `Preuve.portee` (`Mesuree`/`Estimee`) couvrent Automatique / Assisté ; Irréductible est le
  fallback humain, comme pour le RGAA (R-P1 : une preuve ne porte jamais de verdict).

## État des étapes (acceptation de #610, 2026-12-17)

1. ✅ **Données** — livrées : `data/rgesn-2024/referentiel.json` (catalogue),
   `rgesn-2024.json` (fiches officielles, SHA-256 des sources) et `rgesn-mapping.json`
   (mapping des exigences rév. 4 — 78 critères / 84 exigences, 1.3 couvert par une seule exigence, le contact
   publié, la fiche validant le critère sur ce seul fondement ; la vérification du nom
   du référent reste une citation du moyen de test, pas un second verdict).
2. ✅ **Chargeur** — livré : `RgesnCatalog` (`OnceLock`, `by_id`, `count`), testé
   (78 critères, ids canoniques uniques, `prefix_est_connu() == true`).
3. ✅ **Contrôles** — livrés : les contrôles vivent dans
   `rgaa-rs/crates/rgaa-audit-rgesn/controles.toml`, **un fichier unique** embarqué par
   `include_str!` dans le crate d'audit (`src/lib.rs`). Un nouveau contrôle s'ajoute en
   `[[controles]]` dans ce fichier (pas dans un fichier par contrôle), avec `check =
   "nom@revision"` pointant vers `src/checks.rs`, champ `automatisation ∈
   {automatique, assiste, irreductible}` classé depuis le « Moyen de test ou de
   contrôle » du critère :
   - observable navigateur/capture réseau → automatique/assisté ;
   - judgment assumé (pertinence, documents) → assisté, verdict plafonné « à revoir » ;
   - preuve hors de portée (déclaration d'écoconception, contrat d'hébergement) →
     irréductible, sort « à revoir », jamais conforme affirmée.
4. **Fixtures** : `rgaa-audit-rgesn/tests/witness/` — capture locale sans réseau ni
   secret, empreintes et motifs attendus. Tant qu'un corpus `rgaa-test-corpus` n'existe
   pas, la couverture reste celle des tests unitaires et du témoin.
5. ✅ **CI** : `rgaa-audit-rgesn` s'exécute en CI (tests + clippy) ; le témoin tourne
   sans réseau.

## Surface utilisateur

- **CLI** : `rgaa rgesn referentiel` (78 critères + provenance).
  - **Audit complet** : `rgaa rgesn audit --url <adresse> [--out-dir .rgesn-audit]
    [--declaration <ecoconception.yaml>] [--seuils <seuils.toml>]
    [--cle-signature <fichier-hex>] [--date AAAA-MM-JJ]`. Ouvre la page avec Obscura
    (navigateur épinglé), garde le **jeu de preuves** (`jeux/<empreinte>/capture.json`),
    l'**évaluation** (`evaluations/<date>-<empreinte>.json`) et le **rapport**
    (`rapports/<date>-<empreinte>.md`) ; affiche une ligne par critère jugé puis les
    trois chemins. Échoue si aucun document n'a pu être chargé (aucune mesure).
  - **Rejeu hors ligne** : `rgaa rgesn replay --set <jeu> [--date …] [--out-dir …]`
    relit `capture.json` du jeu et réécrit évaluation + rapport, sans navigateur.
  - **Mode capture existante** : `rgaa rgesn audit --capture <capture.json>
    [--format md|json] [--out <fichier>] [mêmes options déclaration/seuils/clé/date]`.
  - **Mode agentique** (option `--agentique`, alias `--ia`, `--agentique-max`) : un agent Rig
    (crate `rgaa-rgesn-agent`) utilise trois outils — lecture de la fiche, résumé
    sanitisé de la capture, exécution d'un contrôle enregistré — pour proposer un
    verdict par exigence sans preuve. Les propositions vont dans
    `StatutExigence::proposition` sous le libellé « à confirmer » ; **aucune
    proposition n'est établie ni signée** (ADR 0008). Mode LLM désactivé par
    défaut (`AgentConfig` / `RGAA_LLM_*`), borné par `--agentique-max`.
  Aucun score dans tous les cas ; la déclaration ne propose qu'un verdict, la
  confirmation signée l'établit.
- **MCP** : outil `a11y.rgesn_audit` (`capture_json`, `declaration_yaml?`, `date?`,
  `seuils_toml?`, `cle_signature_hex?`) — même moteur, classé `FullAudit` dans la licence,
  retourne `{rapport, markdown}`.

## Triage des preuves

- **Mesure** : le document doit être chargé (succès 2xx) — sinon `Non évalué`, jamais « sans objet ».
  Une exigence de mesure sans capture rend `NotTested`, même si un contrôle est déclaré.
- **Protocoles (3.3)** : HTTPS déduit du scheme des URL contrôlées ; IPv6 uniquement sur une
  adresse distante littérale observée ; TLS 1.3 uniquement sur un protocole négocié observé.
  Absence de preuve ⇒ motif explicite et « à revoir », pas « conforme ». `NetworkRequest` porte
  désormais `remote_ip` et `tls_protocol` (champs optionnels, `serde(default)`).
- **Cache (6.2)** : Obscura 0.2.4 n'expose pas `Network.requestServedFromCache` ; un motif
  `cache_reutilisation_non_observable` l'explicite et le critère reste « à revoir ».
- **Hôtes contrôlés** : domaine enregistrable du document, union des `domaines_controles` de
  `controles.toml` (un CDN tiers se déclare explicitement).
- **Déclaration** : une réponse propose, seule une confirmation **signée** (clés du relecteur,
  HMAC-SHA256 sur l'empreinte canonique de la réponse) établit le verdict. Sans clé fournie,
  aucune confirmation n'établit rien. Si la déclaration porte un champ `service`
  (nom de domaine), elle ne s'applique qu'à ce service : à l'audit d'un autre
  domaine, elle est ignorée et les exigences restent « à revoir ». Le rapport
  porte l'empreinte de la capture, l'empreinte de la déclaration prise en
  compte et la date d'évaluation.
- **Motifs** : les URL des motifs et observations sont sanitisées (aucune query/fragment).

## Garde-fous inchangés

- Les seuils du contrôle de performance structurelle (#611) restent dans `seuils.toml`,
  fournis par l'agence — le référentiel confirmé peut en devenir la source, pas l'inverse.
- R14 : aucun libellé « Core Web Vitals / LCP / INP / CLS » dans les sorties.
- Le moteur RGAA n'est pas modifié : `RgesnCatalog` est additif, le registre des mécanismes
  reste la source unique d'attribution des contrôles.
