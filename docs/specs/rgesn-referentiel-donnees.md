# RGESN — contrat de dépôt des données (ticket #612, bloqué par #610)

> Ce que ce document **décrit** est prêt ; ce qu'il **décrit d'avance** n'existe pas encore.
> Conformément à l'[ADR 0008](../adr/0008-statut-et-perimetre-du-rgesn.md), aucun identifiant
> `rgesn:X.Y`, aucune référence légale et aucun numéro de critère n'est écrit dans le dépôt tant
> que l'ADR n'est pas accepté. Cette page fixe la forme du dépôt pour que l'acceptation de #610
> déclenche une opération mécanique, pas un chantier.

## Ce qui est déjà en place (plomberie sans numéros)

- `QualifiedId` qualifie les identifiants par référentiel (`rgaa:` nu sur le wire, préfixe
  inconnu rejeté) — ticket #609. `rgesn` est **réservé** dans `KNOWN_REFERENTIALS`
  (`rgaa-core/src/qualified_id.rs`), sans critère défini.
- `rgaa-core/src/referentiel.rs` charge un référentiel depuis des données : thèmes → critères
  numérotés, invariants (uniques, syntaxe `est_syntaxiquement_valide`, préfixe séparé du
  statut « connu »). Testé contre un référentiel synthétique (`refx:`) — jamais contre des
  identifiants RGESN.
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

## Garde-fous inchangés

- Les seuils du contrôle de performance structurelle (#611) restent dans `seuils.toml`,
  fournis par l'agence — le référentiel confirmé peut en devenir la source, pas l'inverse.
- R14 : aucun libellé « Core Web Vitals / LCP / INP / CLS » dans les sorties.
- Le moteur RGAA n'est pas modifié : `RgesnCatalog` est additif, le registre des mécanismes
  reste la source unique d'attribution des contrôles.
