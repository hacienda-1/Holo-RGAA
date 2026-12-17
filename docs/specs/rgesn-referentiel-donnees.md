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
  - `data/rgesn-2024/rgesn-mapping.json` : mapping rév. 2 (10 exigences citées dans les fiches,
    74 critères dans `a_decouper`), chargé par `MappingRgesn` avec validation des identifiants.
  - `rgaa-core/src/rgesn_donnees.rs` porte les types et un test de cohérence entre les deux jeux.
- `rgaa-audit-rgesn/src/declaration.rs` : déclaration d'équipe (YAML `reponses` / `confirmations`,
  même vocabulaire que `rgesn-audit`), proposition « à confirmer » puis verdict établi après
  confirmation signée ; réponse échue proposée seulement. `RapportRgesn::auditer_avec` agrège le
  verdict du critère à partir de ses exigences, **sans calculer de score**.
- Le pipeline d'analyse porte déjà les niveaux de contrôle : `AnalysisPlugin::tests()` +
  `Preuve.portee` (`Mesuree`/`Estimee`) couvrent Automatique / Assisté ; Irréductible est le
  fallback humain, comme pour le RGAA (R-P1 : une preuve ne porte jamais de verdict).

## Dépôt à l'acceptation de #610 (opération mécanique)

1. **Données** : `rgaa-rs/crates/rgaa-core/data/rgesn-2024/referentiel.json`
   — schéma `FichierReferentiel` (`referentiel: "rgesn"`, `version` = version citée dans
   l'ADR, thèmes, critères avec `priorite`/`difficulte`/`cible`/`tests`). Chaque valeur est
   copiée de la source citée dans l'ADR (URL + date de consultation), jamais de mémoire.
2. **Chargeur** : embarquer le fichier (`include_str!`) dans un `RgesnCatalog` frère de
   `RgaaCatalog` (`OnceLock`, `by_id`, `count`), testé : compte de critères = 78 *si et
   seulement si* l'ADR le confirme, ids canoniques `rgesn:<theme>.<critere>` uniques,
   `prefix_est_connu() == true`.
3. **Contrôles** : un `controles.toml` par contrôle, champ `automatisation ∈
   {automatique, assiste, irreductible}` (pattern `rgaa-audit-performance`), chaque contrôle
   classé à partir du « Moyen de test ou de contrôle » du critère :
   - observable navigateur/capture réseau → automatique ;
   - judgment assumé (pertinence, documents) → assisté, verdict plafonné « à revoir » ;
   - preuve hors de portée (déclaration d'écoconception, contrat d'hébergement) →
     irréductible, sort « à revoir », jamais conforme affirmée.
4. **Fixtures** : `rgaa-test-corpus` — une par contrôle et par cas (passe / échoue / non
   applicable), invariants `registry.rs` respectés (aucun `Pass` depuis une couverture
   partielle, un outil absent n'est jamais un succès).
5. **CI** : un audit RGESN complet sur le corpus local, sans secret ni réseau externe ; le
   rapport n'affirme que ce qui est prouvé.

## Surface utilisateur

- **CLI** : `rgaa rgesn referentiel` (78 critères + provenance) et
  `rgaa rgesn audit --capture <capture.json> [--declaration <ecoconception.yaml>]
  [--date AAAA-MM-JJ] [--format md|json] [--out <fichier>]
  [--seuils <seuils.toml>] [--cle-signature <fichier-hex>]`.
  Aucun navigateur, aucun réseau, aucun score ; la déclaration ne propose qu'un verdict,
  la confirmation signée l'établit.
- **MCP** : outil `a11y.rgesn_audit` (`capture_json`, `declaration_yaml?`, `date?`,
  `seuils_toml?`, `cle_signature_hex?`) — même moteur, classé `FullAudit` dans la licence,
  retourne `{rapport, markdown}`.

## Triage des preuves

- **Mesure** : le document doit être chargé (succès 2xx) — sinon `Non évalué`, jamais « sans objet ».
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
