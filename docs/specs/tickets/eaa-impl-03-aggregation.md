# IMPL-EAA-03 — Agréger applicabilité et couverture par exigence

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#815](https://github.com/hacienda-1/Holo-RGAA/issues/815)
- **Dépendances** : IMPL-EAA-01 et IMPL-EAA-02; l’agrégation technique n’attend pas la conclusion juridique
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Ajouter dans `rgaa-orchestrator` l'agrégation déterministe vers un dossier EAA. Conserver deux axes indépendants : état documenté du service et couverture de chaque exigence applicable. L'agent peut orchestrer une revue mais ne fixe aucun statut.

## Acceptation

- Résultat technique, applicabilité documentée et limites du moteur sont des axes distincts; aucune sortie ne dit `Conforme` ou `Non conforme`.
- `Hors périmètre moteur` exige un classement explicite du référentiel; mapping incomplet bloque le dossier.
- Exemption non documentée ne devient jamais `Exempté`; le crawl n'infère ni exemption ni hors champ.
- Des entrées identiques produisent un dossier identique; aucune branche d'agrégation n'appelle un LLM.

## Avancement

- `rgaa-orchestrator::eaa_review_readiness` agrège déterministement les états typés d’applicabilité et de résultat technique, le mapping, les preuves et la limite moteur. La couverture est `no_finding_on_mapped_controls`, `finding_observed`, `review_required`, `outside_engine` ou `not_applicable`; les IDs inconnus ou dupliqués sont rejetés.
- L’état d’applicabilité au niveau du service est fourni séparément de celui de chaque exigence; les exigences peuvent être prêtes individuellement sans que le dossier global soit prêt si cette revue service manque.
- La fonction n’infère ni applicabilité ni exemption, et ne produit pas de statut de conformité ou de présomption. Une revue `to_establish`, un mapping incomplet ou une preuve absente reste à revoir.
- `rgaa-orchestrator::eaa_journey::execute_eaa_service_dossier` exécute plusieurs plans Obscura, fusionne les observations par exigence et appelle `assemble_eaa_dossier`. L’applicabilité service reste fournie séparément par l’opérateur; les parcours n’infèrent ni exemption ni applicabilité.
- Une capture de parcours sans résultat de contrôle explicite reste `RequiresReview`, même si la navigation, l'arbre AX, axe-core et la capture d'écran réussissent. Tout parcours incomplet reste `RequiresReview` même si axe-core a observé un défaut; le détail du contrôle observé reste dans les notes. `NoFindingObserved` n'est jamais déduit du runner seul; axe-core fournit une preuve de violations et non une conclusion EAA.
- La fusion de plusieurs parcours donne priorité à `RequiresReview` dès qu'un des parcours est incomplet; les détails d'un défaut constaté sont conservés séparément. Ainsi, un parcours incomplet ne peut pas être masqué par un défaut observé dans un autre.
- Écart de contrat à résoudre avant fermeture : le corps GitHub de #815 demande actuellement `Non conforme` après un échec et `Conforme` après couverture complète, alors que la spécification produit et la présente fiche limitent la sortie à des résultats techniques sans conclusion de conformité. Le code émet `finding_observed` et `no_finding_on_mapped_controls`, jamais ces statuts juridiques. Ne pas ajouter de traduction automatique; faire aligner l'acceptation de l'issue avec le contrat validé, notamment après l'avis juridique #811.
- Restent ouverts : le branchement des contrôles EAA spécifiques aux parcours, le rejeu du compte doré/cassettes, les mesures du corpus complet et la clarification d'acceptation ci-dessus. Le profil embarqué conserve des mappings incomplets; l'export de dossier complet reste donc bloqué par conception.
- Vérification après la correction du résultat de parcours incomplet : `cargo fmt --manifest-path rgaa-rs/Cargo.toml --check`, `git diff --check` et `RUSTC_WRAPPER=sccache cargo check --manifest-path rgaa-rs/Cargo.toml -p rgaa-orchestrator` passent. La compilation ciblée a duré 29 min 44 s à cause de la chaîne LanceDB/DataFusion. Aucun test n'a été lancé dans ce passage.
