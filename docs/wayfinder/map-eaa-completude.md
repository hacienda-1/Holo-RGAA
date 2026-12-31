# Wayfinder Map — complétude EAA du profil e-commerce

> Label: `wayfinder:map` · État: ouvert · Profil de départ: commerce électronique consommateur, France · Références de travail: Directive (UE) 2019/882 (EAA), transposition française, ETSI EN 301 549 V4.1.1. Cette carte guide l’implémentation; elle ne décide pas l’applicabilité ni la conformité d’un opérateur.

## Destination

Permettre de produire, pour un service e-commerce déterminé, un dossier descriptif complet et vérifiable qui sépare: applicabilité juridique, exigences techniques, contrôles exécutés, preuves, limites et décisions humaines. Toute inconnue reste visible et bloque une conclusion complète. Aucun score RGAA ne vaut verdict EAA.

## État constaté

- Le profil embarqué sélectionne sept exigences de l’Annexe I: III(a)-(d), IV(g)(i)-(iii). Le crosswalk les rattache à ETSI ZB.4/ZB.5; chaque mapping est `incomplete`, les liens RGAA ne sont pas prouvés et l’export est bloqué.
- Des contrôles métier et des parcours existent. Ils ne couvrent pas encore de façon démontrée toutes les catégories de produits/artefacts, tous les canaux de service, ni les obligations organisationnelles et de dossier.
- La présente carte ne marque aucune exigence « couverte » du seul fait qu’elle apparaît dans un catalogue ou une table de correspondance.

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
| Changements réglementaires et versions | Sources épinglées dans TOML | Surveiller textes consolidés, transposition française, JOUE, version ETSI et retrait/remplacement de références; enregistrer date d’effet et impact par mapping | Nouvelle version entraîne réévaluation des exigences touchées et conservation de l’ancienne trace |

## Chemin de réalisation

### P0 — fiabiliser les données et les portes

1. Vérifier les pinpoints juridiques et techniques directement dans les éditions officielles; renforcer le validateur pour rejeter pages incohérentes et scopes de lignes manquants.
2. Ajouter des tests négatifs sur les pages OJ, pages ETSI, lignes ZB, clauses et scopes, y compris mutations qui gardent un scope global.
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

- Directive (UE) 2019/882, texte officiel: <https://eur-lex.europa.eu/eli/dir/2019/882/oj>.
- ETSI EN 301 549 V4.1.1 (2026-09), dépôt officiel: <https://www.etsi.org/deliver/etsi_en/301500_301599/301549/04.01.01_60/en_301549v040101p.pdf>.
- Spécification existante: [`docs/specs/eaa-ecommerce-implementation.md`](../specs/eaa-ecommerce-implementation.md).
- Profil et crosswalk machine-readable: `rgaa-rs/crates/rgaa-core/data/eaa-2019-882/`.

## Limites et dépendances

Cette carte est un inventaire d’ingénierie fondé sur le texte EAA et le crosswalk ETSI versionné. Elle n’épuise pas les transpositions nationales ni les faits propres à un opérateur. Les points d’interprétation, exemptions, charge disproportionnée, responsabilités, conservation et présomption restent des décisions juridiques. Les parcours authentifiés exigent un mandat et les données sensibles restent sous contrôle de l’opérateur.
