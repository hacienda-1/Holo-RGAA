# IMPL-EAA-05 — Générer le dossier et appliquer le gate EAA

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#817](https://github.com/hacienda-1/Holo-RGAA/issues/817)
- **Dépendances** : IMPL-EAA-03 pour les données techniques; les libellés de conclusion juridique sont exclus du dossier
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Créer le dossier par service dans `rgaa-report` avec les exigences, états, preuves, méthode, date, limites, version du référentiel, applicabilité et éléments d'information annexe V. Réutiliser les vérifications génériques de `guard.rs`, sans leur attribuer des règles EAA qu'elles n'imposent pas.

## Acceptation

- Gate dédié bloque applicabilité absente, exigence applicable sans état/preuve, mapping incomplet et exception sans pièces/revue.
- L'information annexe V reste distinguée des résultats de mesure; les durées de conservation applicables sont séparées par type d'information.
- Le dossier n'affiche pas de label/certificat; les formulations juridiques suivent l'avis validé.
- Pas de présomption par défaut; toute base de présomption est bloquée jusqu'à validation juridique de D. 412-59 et de la couverture.
- Rendu HTML/PDF accessible; aucune donnée ni pièce n'est transmise à une API externe.

## Avancement

- Modèle technique de dossier et gate dédié ajoutés dans `rgaa-report`; le gate exige revue d'applicabilité, mesure/preuve pour les exigences applicables, mapping complet et pièces/revue pour toute exception. Les informations Annexe V sont stockées séparément des mesures.
- L’information publique du service est maintenant distincte de l’annexe V : le gate exige les formats écrit et oral, une description de leur accessibilité, une source, une date et des références de preuve hachées (Code de la consommation, D. 412-57, 2°). Les preuves sont incluses dans le ZIP et visibles dans HTML/PDF. Ce contrôle vérifie leur présence et leur intégrité, pas l’accessibilité réelle des contenus.
- Rendus HTML sémantique et PDF/UA natif (feature `pdf-native`) ajoutés derrière le gate; le PDF utilise le moteur balisé existant et une police fournie localement. Aucune transmission vers une API externe n'est effectuée.
- Politiques de conservation distinctes ajoutées au modèle, au gate et aux rendus : information publique sur le service, dont celle de l’annexe V (tant que le service est disponible), évaluations de modification fondamentale/charge disproportionnée (cinq ans après dernière fourniture), et preuves techniques (durée opérateur à documenter; aucune durée uniforme EAA n'est avancée). Sources de base : Directive 2019/882, art. 13(2) et 14(3); Code de la consommation, D. 412-57 et D. 412-60. À faire confirmer par le juriste.
- Les rendus distinguent revue d'applicabilité, mesures/preuves, limites et section d'information Annexe V. Ils n'affichent aucun statut automatique, conformité, certificat ou présomption.
- Vérifié après l’ajout des politiques typées : `cargo nextest run --manifest-path rgaa-rs/Cargo.toml -p rgaa-report` (135 passés, 1 ignoré), le test PDF/UA EAA ciblé (1 passé), Clippy ciblé, `cargo fmt --check` et `git diff --check` passent.
- Le profil embarqué fournit des méthodes et contrôles de revue, mais marque le crosswalk technique incomplet: les citations génériques EN ne remplacent pas les clauses précises ni les liens de critères RGAA. Le dossier peut être assemblé comme brouillon interne; le gate bloque l’export tant que ce mapping manque. L’avis Wayfinder EAA-03 reste ouvert pour toute conclusion juridique, exemption ou présomption.
- Le gate vérifie désormais la complétude de la méthode profil, des décisions d’applicabilité documentées, des observations et preuves applicables, ainsi que des rubriques requises de l’annexe V; les mesures `requires_review` échouent.
- Le dossier porte maintenant la référence/version du levier et sa date de revue déclarée. Ces champs assurent la traçabilité des métadonnées; ils ne vérifient ni la source du levier ni l’identité/approbation du réviseur.
- `rgaa-orchestrator::eaa_dossier::assemble_eaa_dossier` transforme désormais les revues, mesures et références d’observation fournies en enregistrements du modèle de dossier. Les champs absents restent absents et la readiness est retournée séparément; l’adaptateur ne crée aucune décision. Le rendu reste soumis au gate EAA de `rgaa-report`.
- `rgaa-orchestrator::eaa_journey::execute_eaa_service_dossier` peut désormais exécuter plusieurs plans d’observation, fusionner les preuves associées à plusieurs parcours d’une exigence, puis produire le dossier technique draft. Aucun `NoFindingObserved` ne contourne la revue d’applicabilité ou le gate d’export.
- Depuis le contrat qui garde `RequiresReview` après une capture : les 4 tests EAA ciblés de l’orchestrateur passent. La suite combinée `rgaa-core`, `rgaa-leviers`, `rgaa-obscura`, `rgaa-orchestrator` et `rgaa-report` passe (663 tests, 19 ignorés); formatage et Clippy `--all-targets` passent aussi. Cela ne couvre pas encore la chaîne de rejeu cassette → dossier puis stockage des bundles de compte.
- Les mesures, décisions d’applicabilité et exceptions exigent des références au format `sha256:<digest>:<artifact_id>`. Le helper calcule SHA-256 des octets et les tests du gate refusent les références non hachées. Le gate ne résout pas ces références vers un bundle archivé : la reconstruction des pièces reste à implémenter.
- La suite combinée actuelle inclut les tests `rgaa-report` et `eaa_corpus_flow`; les contrôles du gate et des rendus EAA passent. Le test navigateur local passe avec Chromium Playwright et archive arbre AX, axe-core et candidats de libellé; il ne construit pas encore un dossier à partir de cette session navigateur.
- Vérifié : les rendus HTML et PDF/UA compilent; le test PDF EAA valide les sections balisées, la langue, les marqueurs PDF/UA et le refus d’un dossier incomplet.
- `EvidenceStore::read_verified` relit un artefact local seulement si son chemin reste dans le magasin, son nom correspond au type et au SHA-256, et ses octets passent de nouveau le contrôle d’empreinte. `read_hashed_reference` résout aussi les références compactes `sha256:<digest>:<artifact_id>` du dossier, sans exposer le chemin local. Tests ciblés : lecture, altération et tentative de sortie du magasin; Clippy Obscura ciblé passe.
- `rgaa-orchestrator::eaa_dossier::write_eaa_dossier_archive` produit un ZIP autonome avec `dossier.json`, le rendu HTML et les pièces brutes résolues depuis `EvidenceStore`. Le gate est vérifié avant la lecture des pièces, et chaque référence est revalidée par SHA-256. Les fixtures actuelles vérifient le refus du profil draft; le contenu d’un ZIP exporté avec un crosswalk complet n’est plus couvert par un test tant qu’aucun fixture complet et défendable n’est disponible.
- Le stockage et les routes authentifiées de création/téléchargement du ZIP sont maintenant raccordés, avec portée `(org_id, compte_id)`, suppression à l’expiration et durée positive configurée par l’opérateur. La route valide le contenu de l’archive, le gate et les empreintes des preuves avant persistance; l’expiration des dossiers EAA est distincte des politiques de conservation des autres catégories de preuve. Le profil embarqué garde les sept mappings en état `incomplete`, donc le gate refuse encore les archives : le branchement API est prêt, mais l’export d’un dossier complet reste bloqué jusqu’à résolution du crosswalk technique et revue des liens RGAA.

## Vérification après révision des fixtures

Les fixtures de rapport, archive et corpus ont été modifiées pour vérifier explicitement le refus du profil embarqué incomplet. Aucun test n'a été exécuté après ces changements; les résultats de tests plus haut sont historiques et ne valident pas l'état courant de ces fixtures.
