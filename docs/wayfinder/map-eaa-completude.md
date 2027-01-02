# Wayfinder Map — complétude EAA du profil e-commerce

> Label: `wayfinder:map` · État: ouvert · Profil de départ: commerce électronique consommateur, France · Références de travail: Directive (UE) 2019/882 (EAA), transposition française, ETSI EN 301 549 V4.1.1. Cette carte guide l’implémentation; elle ne décide pas l’applicabilité ni la conformité d’un opérateur.

## Destination

Permettre de produire, pour un service e-commerce déterminé, un dossier descriptif complet et vérifiable qui sépare: applicabilité juridique, exigences techniques, contrôles exécutés, preuves, limites et décisions humaines. Toute inconnue reste visible et bloque une conclusion complète. Aucun score RGAA ne vaut verdict EAA.

## État constaté

- Le profil embarqué sélectionne sept exigences de l’Annexe I: III(a)-(d), IV(g)(i)-(iii). Le crosswalk les rattache à ETSI ZB.4/ZB.5; chaque mapping est `incomplete`, les liens RGAA ne sont pas prouvés et l’export est bloqué.
- Des contrôles métier et des parcours existent. Ils ne couvrent pas encore de façon démontrée toutes les catégories de produits/artefacts, tous les canaux de service, ni les obligations organisationnelles et de dossier.
- La présente carte ne marque aucune exigence « couverte » du seul fait qu’elle apparaît dans un catalogue ou une table de correspondance.

## Suivi de livraison des issues EAA (snapshot du 2027-01-02)

Inventaire des issues ouvertes trouvées avec la requête GitHub `EAA in:title`, complété par les issues filles directement reliées. Les états ci-dessous sont un suivi GitHub, pas une preuve que l’exigence entière est livrée. Les PR ouvertes ne ferment pas leurs issues et ne prouvent pas à elles seules la couverture de bout en bout.

| Issue | État GitHub / livraison | Porte restante |
|---|---|---|
| [#1274 complétude du profil](https://github.com/hacienda-1/Holo-RGAA/issues/1274) | ouverte; la carte est proposée dans [#1346](https://github.com/hacienda-1/Holo-RGAA/pull/1346), dont la CI est en file d’attente | réconcilier toutes les issues filles, le crosswalk, le dossier exportable et les dépendances juridiques |
| [#815 agrégation](https://github.com/hacienda-1/Holo-RGAA/issues/815) | fermée le 2 janv. après alignement des critères; agrégateur livré par #908, sans verdict EAA | le crosswalk et l’export complet restent bloqués par le mapping incomplet et sont suivis dans #817/#1250; l’avis juridique public reste dans #811 |
| [#817 dossier/gate](https://github.com/hacienda-1/Holo-RGAA/issues/817) | ouverte; #1250 ajoute gate et paquet de preuves; tous les checks applicables passent, CodeRabbit est sauté et aucune revue humaine n’est enregistrée | export bloqué par le mapping incomplet; revue juridique requise |
| [#818 corpus](https://github.com/hacienda-1/Holo-RGAA/issues/818) | ouverte; #1250 ajoute des fixtures synthétiques et un rejeu limité | corpus complet, seuils F-EAA-10 et attentes juridiques non validés |
| [#819 leviers EAA](https://github.com/hacienda-1/Holo-RGAA/issues/819) | ouverte; garde de fraîcheur revue/versionnée déjà présente sur master; leviers EAA sans revue datée donc inactifs | revue juridique humaine datée et rattachement métier requis avant d’activer une opportunité EAA |
| [#1275 mobile natif](https://github.com/hacienda-1/Holo-RGAA/issues/1275) | ouverte; [#1319](https://github.com/hacienda-1/Holo-RGAA/pull/1319) et [#1324](https://github.com/hacienda-1/Holo-RGAA/pull/1324) ont leurs checks applicables au vert | contrat et POC présents; collecte Android/iOS sur vrais appareils toujours absente |
| [#1276 documents et produits](https://github.com/hacienda-1/Holo-RGAA/issues/1276) | ouverte; specs dans [#1290](https://github.com/hacienda-1/Holo-RGAA/pull/1290), PR ouverte et mergeable, revue absente; sous-issues #1287/#1288/#1289 reliées aux PR #1292/#1298/#1321 | respecter l’ordre de pile #1292 puis #1298; obtenir la CI de #1292, #1298 et #1321 et les revues avant fermeture |
| [#1277 checkout et prestataires](https://github.com/hacienda-1/Holo-RGAA/issues/1277) | ouverte; [#1320](https://github.com/hacienda-1/Holo-RGAA/pull/1320) head `7122b256`; références SHA strictes, dates ISO et validité UTC à la date d’évaluation; le test de preuve prestataire manquante passe localement, CI relancée | terminer CI et revue; confirmer les parcours et rapports de fournisseurs réellement utilisés |
| [#1287 inventaire d’artefacts](https://github.com/hacienda-1/Holo-RGAA/issues/1287) | ouverte; [#1292](https://github.com/hacienda-1/Holo-RGAA/pull/1292) head `0ad8dbdc`; chemins locaux détectés dans champs `clé=valeur`, backticks et chevrons; contrôles/limites rendus en HTML; constats CodeRabbit traités; plusieurs checks passent, d’autres restent en file | obtenir CI complète et revue; vérifier la compatibilité des archives, puis intégrer la branche documents |
| [#1288 documents numériques](https://github.com/hacienda-1/Holo-RGAA/issues/1288) | ouverte; [#1298](https://github.com/hacienda-1/Holo-RGAA/pull/1298) head `4c998a6c`; l’écriture locale est limitée à 100 documents et 64 Mio cumulés, le dépassement reste `RequiresReview`; 248 tests orchestrateur, Clippy et Format passent localement, CI GitHub relancée | attendre CI et revue de #1292, puis #1298; valider la pile avant fermeture |
| [#1289 inventaire produits TIC](https://github.com/hacienda-1/Holo-RGAA/issues/1289) | ouverte; [#1321](https://github.com/hacienda-1/Holo-RGAA/pull/1321) head `3f8e1b6d`; version observée datée, revue fraîche exigée et date rendue en HTML/PDF; le lint Clippy fautif est corrigé et les checks repartent | terminer CI et revue; confirmer que les anciens dossiers sans date restent bloqués jusqu’à revue |
| [#811 validation juridique](https://github.com/hacienda-1/Holo-RGAA/issues/811) | ouverte, `ready-for-human`; [#1242](https://github.com/hacienda-1/Holo-RGAA/pull/1242) apporte la revue interne, prête à la revue et CI verte; juriste externe non désigné | avis humain daté sur libellés, applicabilité, conservation, présomption et sorties publiables |
| [#171 finitions EAA](https://github.com/hacienda-1/Holo-RGAA/issues/171) | ouverte; note périmée corrigée : ETSI prévoit la citation V4.1.1 au JOUE le 22 janv. 2027, ce n’est pas encore un fait | surveiller le JOUE et garder V4.1.1 comme référence technique seulement tant que la citation n’est pas confirmée |
| [#177 glossaire EAA](https://github.com/hacienda-1/Holo-RGAA/issues/177) | ouverte; termes et champs déjà présents; glossaire toujours marqué « à valider juridiquement » | valider définitions, champs, conservation et conditions de présomption avec un juriste |
| [#1053 automatisation juridique](https://github.com/hacienda-1/Holo-RGAA/issues/1053) | ouverte; sources/versionnage, journal et signature livrés ailleurs; mapping EAA incomplet et export bloqué | terminer le mapping et la génération après la résolution de #811 et l’approbation des faits juridiques |
| [#1059 capacités avancées](https://github.com/hacienda-1/Holo-RGAA/issues/1059) | ouverte; spécification produit transversale EAA/AEO/GEO/connecteurs | maintenir le lien avec #811/#1053; ce ticket large ne prouve pas les critères d’implémentation e-commerce |
| [#441 socle cabinet](https://github.com/hacienda-1/Holo-RGAA/issues/441) | ouverte; carte produit/audit transverse | garder comme objectif de démonstration en cabinet, séparé de la couverture technique du profil |
| [#446 modèle de prix](https://github.com/hacienda-1/Holo-RGAA/issues/446) | ouverte; sujet de modèle économique RGAA/EAA | hors gate technique EAA; aucune décision de conformité ne doit dépendre du pricing |
| Issues avec « EAA » seulement dans le corps | ouvertes et transverses : [#1041](https://github.com/hacienda-1/Holo-RGAA/issues/1041), [#1043](https://github.com/hacienda-1/Holo-RGAA/issues/1043), [#1057](https://github.com/hacienda-1/Holo-RGAA/issues/1057), [#1058](https://github.com/hacienda-1/Holo-RGAA/issues/1058), [#834](https://github.com/hacienda-1/Holo-RGAA/issues/834), [#1218](https://github.com/hacienda-1/Holo-RGAA/issues/1218), [#152](https://github.com/hacienda-1/Holo-RGAA/issues/152), [#563](https://github.com/hacienda-1/Holo-RGAA/issues/563), [#191](https://github.com/hacienda-1/Holo-RGAA/issues/191), [#568](https://github.com/hacienda-1/Holo-RGAA/issues/568), [#169](https://github.com/hacienda-1/Holo-RGAA/issues/169), [#565](https://github.com/hacienda-1/Holo-RGAA/issues/565), [#564](https://github.com/hacienda-1/Holo-RGAA/issues/564), [#566](https://github.com/hacienda-1/Holo-RGAA/issues/566), [#562](https://github.com/hacienda-1/Holo-RGAA/issues/562) | conserver leur propre périmètre Wayfinder/produit; ne pas les fermer comme doublons du profil e-commerce sans lien et preuve explicites |

Les changements de pinpoints OJ, de scopes par ligne et le test d’inclusion ZIP des preuves hors moteur sont poussés dans #1250 (head `a9ed0191`). Tous ses checks applicables passent, y compris Intel macOS, Windows, Build & Test, Clippy et E2E; CodeRabbit est sauté et aucune review humaine n’est enregistrée. Sur #1292, les deux constats CodeRabbit sont corrigés, avec tests des chemins locaux intégrés aux libellés et enveloppés en backticks/chevrons; le head courant est `0ad8dbdc`, 13 checks sont passés et 4 restent en file/en cours. #1298 (`4c998a6c`) borne aussi les pièces fournies localement avant écriture; Format, les 248 tests de `rgaa-orchestrator` et Clippy passent localement, mais sa CI GitHub est en file d’attente. Sur #1320, le test de preuve prestataire manquante est isolé de références fixture invalides et passe localement; le head `7122b256` a sa CI en file. #1321 (`3f8e1b6d`) corrige le lint `unnecessary_map_or`; Clippy du crate `rgaa-report` passe localement et la CI est relancée. Aucune revue humaine n’est enregistrée sur ces PR. #1319 et #1324 ont leurs checks applicables au vert, sans collecte sur appareils physiques. #1346 est ouverte; sa CI est en file d’attente après la mise à jour de la carte. Le crosswalk ne marque toujours aucune correspondance RGAA comme prouvée.

## Carte de complétude réglementaire

| Domaine EAA | État dans le dépôt | Travail nécessaire pour fermer | Porte de sortie |
|---|---|---|---|
| Article 2 — champ, catégories, exclusions et exemptions | Profil e-commerce étroit; décision d’applicabilité humaine | Modéliser faits et justificatifs: type de service, destinataires, date, exemptions applicables, microentreprise et conditions pertinentes; conserver la base juridique/version et l’auteur de la décision | Applicabilité établie ou exception motivée, revue humaine datée |
| Articles 3–4 — définitions et exigences générales | Définition de service enregistrée; portée technique partielle | Inventorier fonctions, composants, informations, produits utilisés et acteurs; expliciter quelles exigences concernent service vs produit et leurs frontières | Chaque fonction/artefact est attribué à une exigence, un opérateur ou une exclusion justifiée |
| Annexe I, III(a) — produits utilisés pour fournir le service | Ligne ZB.4 dynamique, sans liste fixe de clauses | Inventaire des produits TIC concernés et application des exigences produits pertinentes (Sections I/II, tableaux ZB applicables); distinguer produit fourni/utilisé de service web | Inventaire validé, références techniques et contrôles par catégorie |
| Annexe I, III(b) — information du service | Sept sous-lignes ZB.4 présentes; scopes conditionnels à compléter/valider | Couvrir information multisensorielle, compréhensible, perceptible, formats texte alternatifs, présentation du texte, alternatives non textuelles et information électronique; classifier web, documents non-web, logiciel, support et modes réellement fournis | Pour chaque ligne, clauses auto-portées, conditions vérifiées, artefacts et preuves rattachés |
| Annexe I, III(c) — sites et services mobiles | Références EN 4.2/9/11 présentes, mapping RGAA non prouvé | Recenser pages, vues web embarquées, fonctions mobiles et contenus tiers; vérifier la version WCAG/EN applicable, les critères et écarts; séparer web et logiciel non-web | Couverture par artefact et parcours représentatifs, avec limites explicites |
| Annexe I, III(d) — support | Ligne conditionnelle enregistrée | Inventorier helpdesk, téléphone, chat, formation, support technique, relais; vérifier information d’accessibilité et moyens de communication proposés | Canaux disponibles testés ou indisponibilité justifiée |
| Annexe I, IV(g)(i) — information accessibilité des offres | Contrôle de présence/source; statut incomplet | Échantillonner les informations effectivement fournies par l’opérateur économique responsable, tracer leur provenance et leur présentation accessible; ne pas inventer une obligation de créer l’information absente | Échantillonnage reproductible et responsabilités attribuées |
| Annexe I, IV(g)(ii)-(iii) — identification, sécurité, paiement, signature | Contrôles et parcours assistés existent; frontière tiers incomplète | Cartographier fonctionnalités fournies comme service vs produit, méthodes proposées, prestataires, étapes authentifiées et alternatives; recueillir mandat avant interaction; ne jamais inférer la conformité d’un tiers | Chaque fonction/méthode a propriétaire, preuve, état de revue et limite |
| Annexe I, VII — performance fonctionnelle conditionnelle | Mécanisme conditionnel présent, aucune fonction déclarée non couverte | Pour toute fonction non traitée par I–VI, documenter l’analyse de lacune, critère fonctionnel pertinent et raisons; remplacement technique uniquement si les conditions légales et équivalence/accessibilité accrue sont établies | Activation par revue humaine sourcée; aucune activation globale par défaut |
| Articles 5–12 — obligations opérateur, documentation et coopération | Modèle de dossier partiel; workflows opérationnels incomplets | Identifier processus et responsabilités: conception/fourniture, surveillance continue, traitement des changements, coopération et conservation; traduire les obligations applicables en tâches et preuves | Responsables et événements auditables; conservation et accès définis après validation juridique |
| Article 13 — mesures correctives | Notification/dépôt automatique hors produit; correction peu intégrée | Workflow interne de constat, correction, vérification, historique et escalade; séparer assistance produit du dépôt légal et faire valider les délais/libellés | Traçabilité du constat à la clôture, sans action légale automatique |
| Article 14 — autorités compétentes | Hors flux technique actuel | Définir le dossier d’informations transmissibles, contrôle d’accès et export; vérifier juridiction, autorité et exigences nationales avec juriste | Export contrôlé, humain responsable, contenu et destinataire validés |
| Article 15 — présomption de conformité | Aucun effet juridique déclaré; EN 301 549 épinglée comme référence technique | Vérifier publication au JOUE, actes d’exécution, spécifications harmonisées et articulation avec le droit français en vigueur; versionner la décision juridique | Aucun affichage de présomption sans source juridique explicite, datée et approuvée |
| Annexe V — information publique du fournisseur | Contenu de dossier listé; publication, formats oral/écrit, durée et surveillance non démontrés | Produire description accessible du service, explications de fonctionnement, explication des exigences satisfaites et informations sur processus/surveillance; rendre public en écrit et oral de manière accessible et conserver pendant le service | Chaque élément a contenu, URI/canal, preuve d’accessibilité, date et historique |
| Annexe VI — critères d’évaluation de la charge disproportionnée | Pas de décision structurée | Prévoir collecte des critères économiques/organisationnels requis, justification, version, approbateur et réévaluation; ne pas calculer une exemption par défaut | Dossier distinct, complet et validé par responsable/juriste |
| Preuves et échantillonnage | Corpus de démonstration et preuves partielles | Définir méthode, couverture, taille/choix des échantillons, date, environnement, artefact, résultat, provenance, limites et reproductibilité; intégrer documents et parcours sous mandat | Une preuve soutient chaque contrôle; absence/ambiguïté = revue requise |
| RGAA ↔ EAA | Liens déclarés non prouvés; écart de version WCAG signalé | Établir correspondance critère-par-critère et clauses, justifier couverture totale/partielle/nulle et exigences hors moteur; valider techniquement et juridiquement | Aucun mapping `proven` sans justification, revue et version de référentiels |
| Changements réglementaires et versions | Sources épinglées dans TOML; EN 301 549 V4.1.1 publiée, citation EAA au JOUE attendue selon ETSI le 22 janvier 2027 mais non confirmée | Vérifier la publication effective au JOUE et le périmètre des clauses citées; surveiller textes consolidés, transposition française et retrait/remplacement de références; enregistrer date d’effet et impact par mapping | Aucune présomption avant la citation officielle; nouvelle version entraîne réévaluation des exigences touchées et conservation de l’ancienne trace |

## Chemin de réalisation

### P0 — fiabiliser les données et les portes

1. Les pinpoints OJ p. 102–104 sont vérifiés contre le PDF officiel; poursuivre la vérification des pinpoints ETSI, et garder le validateur qui rejette pages incohérentes et scopes de lignes manquants.
2. Les tests négatifs sur pinpoints OJ, pages ETSI, lignes ZB, clauses et scopes sont présents dans #1250; garder le gate et vérifier l’archive de preuve hors moteur avant fermeture.
3. Introduire un registre d’applicabilité par service et artefact: inconnu, applicable, non applicable avec motif et source; ne pas assimiler `incomplete` à `not_applicable`.

### P1 — fermer la couverture technique de service

4. Inventorier produits/ICT, pages web, vues mobiles, logiciels, documents, informations produits, canaux support et intégrations de tiers.
5. Décomposer III(b) par ligne ZB, préciser les préconditions de clauses et relier chaque ligne aux contrôles et preuves effectivement exécutés.
6. Étendre les parcours à l’information non-web et au support; définir mesures manuelles/assistées et « requires review » lorsque l’automatisation ne suffit pas.
7. Fermer IV(g) par fonction de vente, identification, sécurité, paiement et signature, avec rôles fournisseur/opérateur et traces d’autorisation pour parcours connectés.

### P2 — obligations et dossier

8. Construire les workflows de correction, coopération et préparation d’informations pour autorités; aucun dépôt automatique.
9. Rendre l’Annexe V exploitable: publication accessible écrite/orale, preuve, date, rétention et surveillance continue.
10. Ajouter l’Annexe VI comme dossier de décision séparé, avec validation humaine et réexamen; aucun moteur ne conclut seul à une charge disproportionnée.
11. Compléter le corpus avec cas positifs/négatifs et preuves représentatives pour chaque exigence, artefact et frontière de responsabilité.

### P3 — correspondance, validation et maintenance

12. Valider les liens RGAA ↔ EAA et les exigences hors moteur; garder distincts couverture technique et statut juridique.
13. Faire relire les interprétations, libellés, exemptions, conservation et présomption par un juriste compétent en droit français/EAA.
14. Mettre en place la veille/versionnage et une procédure de réévaluation qui bloque la publication si une source est dépassée.

## Conditions de fermeture

- Toutes les obligations applicables du profil ont un état explicite; aucun trou de périmètre n’est masqué par une liste de clauses générique.
- Chaque exigence possède source/version/pinpoint vérifiés, conditions d’applicabilité, artefacts, contrôles, preuves, limites et décision attendue.
- Les contrôles incomplets, preuves absentes et tiers non vérifiés produisent une revue requise et bloquent toute sortie déclarée complète.
- Les informations Annexe V sont rédigées et publiées selon les modalités applicables, avec preuves et durée de conservation définies.
- Les décisions Articles 2, 13–15, Annexe VI et droit français ont une approbation humaine versionnée; aucune présomption n’est inférée de la seule norme ETSI.
- Le corpus passe les cas limites et le dossier est reproductible depuis ses sources, versions et preuves.

## Sources de référence

- Directive (UE) 2019/882, texte officiel: <https://eur-lex.europa.eu/eli/dir/2019/882/oj>; Annex I, III(a)–(b), p. 102: <https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX%3A32019L0882#page=33>; III(c)–(d), p. 103: <https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX%3A32019L0882#page=34>; IV(g), p. 104: <https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX%3A32019L0882#page=35>.
- ETSI EN 301 549 V4.1.1 (2026-09), dépôt officiel: <https://www.etsi.org/deliver/etsi_en/301500_301599/301549/04.01.01_60/en_301549v040101p.pdf>.
- État ETSI du programme de travail au 1er janvier 2027, avec prochaine étape « Citation in the OJ (2027-01-22) »: <https://portal.etsi.org/webapp/WorkProgram/Frame_WorkItemList.asp?butHarmonized=Search&butPredefined=Search&optDisplay=100&qDIRECTIVE=2016%2F2102%2FEU&qHARMONIZED=True&qSORT=DIRECTIVES>; le Centre AccessibleEU indique que V4.1.1 n’est pas encore la référence légale EAA avant citation: <https://accessible-eu-centre.ec.europa.eu/content-corner/news/european-accessibility-standard-en-301-549-has-been-updated-2026-09-07_en>.
- Spécification existante: [`docs/specs/eaa-ecommerce-implementation.md`](../specs/eaa-ecommerce-implementation.md).
- Profil et crosswalk machine-readable: `rgaa-rs/crates/rgaa-core/data/eaa-2019-882/`.

## Limites et dépendances

Cette carte est un inventaire d’ingénierie fondé sur le texte EAA et le crosswalk ETSI versionné. Elle n’épuise pas les transpositions nationales ni les faits propres à un opérateur. Les points d’interprétation, exemptions, charge disproportionnée, responsabilités, conservation et présomption restent des décisions juridiques. Les parcours authentifiés exigent un mandat et les données sensibles restent sous contrôle de l’opérateur.
