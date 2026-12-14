# IMPL-EAA-06 — Ajouter le compte doré et les contrôles de non-régression

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#818](https://github.com/hacienda-1/Holo-RGAA/issues/818)
- **Dépendances** : IMPL-EAA-02 à IMPL-EAA-05 pour les flux techniques; aucun attendu juridique n’est fabriqué par le corpus
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Progression

- [x] Ajouter un échantillon local fictif Atelier Boréal et des observations techniques versionnées, référencées aux identifiants EAA du profil.
- [x] Ajouter un test déterministe qui vérifie la version, les références, les artefacts locaux et l'absence de statut juridique ou de conformité évalué.
- [x] Ajouter les trois PDF synthétiques (balisé, non balisé, image seule) et vérifier localement leur présence, leurs propriétés techniques déclarées, taille et empreinte FNV-1a.
- [x] Faire passer les observations synthétiques du corpus local dans `rgaa-report` via le gate EAA et le rendu HTML, avec état déterministe par exigence et sans statut juridique.
- [x] Versionner un état technique attendu pour chacune des exigences du profil et vérifier que deux assemblages du dossier produisent des octets JSON identiques.
- [x] Vérifier qu'une mesure sans preuve est refusée par le gate.
- [x] Vérifier la présence et l’intégrité des artefacts locaux référencés par le manifeste.
- [x] Ajouter un sidecar Poppler local qui rapporte balisage, nombre de pages, langue déclarée, texte extractible et empreintes des extractions/structures, sans texte du document ni verdict.
- [x] Tester le sidecar sur PDF balisé, non balisé et image seule, ainsi que ses limites d’entrée et l’échec fermé si Poppler manque.
- [x] Ajouter un inventaire local, déterministe et assisté de candidats d'information de service/support sur captures HTML, avec variantes positives/négatives versionnées (`information/expected-controls-v1.json`); les liens e-mail/téléphone ne comptent jamais comme preuve d'information d'accessibilité.
- [x] Exposer dans `PageSummary` les liens extraits de chaque page échantillonnée, triés pour garantir un ordre stable; ajouter un téléchargement PDF public borné qui conserve la politique de résolution DNS anti-rebinding du spider.
- [ ] Valider les gates CI et seuils F-EAA-10 sur le corpus complet.

Mesure locale reproductible ajoutée pour l'inventaire de phrases service/support :
`cd rgaa-rs && python3 tools/eaa_corpus_metrics.py` produit un JSON ordonné
stable, avec annotations attendues, candidats observés, SHA-256 des deux
captures, rappel et faux positifs. Résultat actuel : 8 vrais positifs, 0 faux
négatif, 0 faux positif sur les topics explicitement négatifs (rappel fixture
100 %). La capture « contact only » attend explicitement l'absence des six
topics autres que le service client; les contacts restent séparés.

Cette mesure dépasse le seuil numérique de 70 % uniquement pour ces fixtures
synthétiques du détecteur de phrases. Elle ne mesure pas F-EAA-10 au niveau du
profil. Le seuil automatique ≥ 90 % reste non mesurable (aucune exigence du
profil n'est classée automatique); le seuil assisté ≥ 70 % reste non vérifié au
niveau profil (échantillonnage non représentatif et observations synthétiques).
Les claims du corpus continuent à déclarer applicabilité et conformité
`not_assessed`; aucune conformité n'est inférée.

Les états attendus distinguent maintenant `finding_observed`, `requires_review` et `out_of_engine`; le test du dossier vérifie chacun contre le profil. Le rappel global F-EAA-10 reste non mesuré : le profil ne déclare aucune exigence `automatic`, et les deux exigences assistées n’ont encore que des échantillons synthétiques, pas un échantillonnage représentatif de contrôles EAA. Le seuil de 90 % ne peut donc pas être calculé à partir du profil actuel sans inventer son dénominateur. Le test du sidecar service/support mesure séparément son rappel sur ses fixtures, et ne vaut pas rappel du profil EAA.

Le PRD chiffre F-EAA-10 : rappel ≥ 90 % sur exigences Automatiques, rappel ≥ 70 % sur Assistées, zéro exigence déclarée « Conforme » sans couverture, zéro affirmation sans preuve, et dossier identique entre deux passages. Les contrôles d’absence de couverture/preuve sont partiellement exercés par le gate. Un test calcule désormais le rappel et les faux positifs du détecteur assisté d'information/support sur les deux captures HTML de référence (seuil de rappel 70 %, zéro faux positif); cette métrique ne couvre que les expressions du sidecar sur ces fixtures synthétiques, pas le rappel F-EAA-10 du profil. Les observations générales restent des annotations synthétiques, pas les sorties d'un rejeu des parcours/cassettes.

Le sidecar PDF est dans `rgaa-rs/tools/eaa_pdf_probe.py`; il dépend des exécutables Poppler locaux `pdfinfo` et `pdftotext`. Il accepte un manifeste local ou un chemin vers un PDF déjà téléchargé; il ne récupère jamais les URL source. `PageSummary` contient les liens propres à chaque page. `rgaa-spider::download_public_pdf` télécharge les candidats HTTP(S) publics sans proxy, avec DNS anti-rebinding, redirections manuelles bornées, limite de 32 MiB et contrôle de signature. L'entrée normale `execute_eaa_service_dossier` (y compris le mode bridge) traite les `sampled_pages` présentes dans son contexte : elle stocke la page capturée et le PDF dans `EvidenceStore`, lance le sidecar embarqué localement, lie les références hachées et le rapport JSON au dossier et à son ZIP. Les erreurs de téléchargement ou d'analyse restent des observations à revue humaine, pas des statuts. La collecte est bornée à 10 téléchargements et 64 MiB par dossier. La langue est exposée comme observation d’un token `/Lang` dans le flux brut, pas comme déclaration PDF validée; l’ordre extrait et les éléments de structure restent à revue humaine. L'inventaire service/support est dans `rgaa-rs/tools/eaa_service_info_probe.py`; il détecte seulement des candidats de phrases pour le descriptif, le fonctionnement, l'accessibilité, la compatibilité, le support et la surveillance du service dans des captures locales, puis force une revue humaine. Les contacts sont comptés séparément. Vérification exécutée : tests Rust ciblés de `rgaa-spider`, `rgaa-orchestrator` et `rgaa-report`, dont le rejeu du sidecar sur le PDF balisé local; tests Python du sidecar et des variantes d'information. Le téléchargement depuis un hôte public réel et les rappels globaux F-EAA-7/F-EAA-10 restent à mesurer.

Le corpus reste synthétique et local; il teste la traçabilité, l’inspection PDF, le contrat du dossier et des métriques limitées, pas la justesse d'une conclusion juridique ni la performance globale d'un moteur sur les exigences EAA. Le manifeste `observations-v1.json` (version 1.2.0) inclut désormais au moins un échantillon par exigence du profil; l’inventaire produit et l’information vendeur restent explicitement à revue humaine. Il versionne aussi les attentes axe et les divergences de nom à revue. Le test Chromium détecte effectivement l'image sans alternative et joint le candidat du champ checkout; il ne détecte pas automatiquement le contenu des horaires en image, qui reste à revue. Le rejeu navigateur n'est pas encore raccordé au dossier/cassette et les rappels globaux F-EAA-10 restent ouverts.

`rgaa-orchestrator::eaa_dossier::assemble_eaa_dossier` raccorde maintenant les observations typées au modèle de dossier; un test unitaire vérifie qu’il copie les mesures fournies et laisse les observations manquantes à revoir. Le compte doré ne traverse pas encore ce raccordement depuis les cassettes et les résultats des sondes; les seuils de rappel F-EAA-10 restent donc non mesurés.

`rgaa-orchestrator::eaa_journey::execute_eaa_service_dossier` relie maintenant plusieurs plans aux enregistrements du dossier et a un test simulé de fusion des preuves partagées. Cela ne remplace pas le rejeu du compte Atelier Boréal : les cassettes et les sorties réelles des sondes ne sont pas encore les entrées de cet adaptateur.

## Travail

Ajouter dans `rgaa-test-corpus` un service e-commerce synthétique à défauts connus, avec parcours, pages d'échantillon, information/support, PDF tagué, non tagué et scanné. Versionner les preuves, résultats de contrôle et états attendus; utiliser le rejeu cassette.

## Acceptation

- Rejeu déterministe sans réseau réel et résultats identiques entre passages.
- CI bloque toute exigence `Conforme` sans couverture ou preuve, toute affirmation non sourcée, et tout export qui contourne le gate.
- Mesures automatiques/assistées évaluées séparément selon les seuils F-EAA-10 après validation du corpus.
