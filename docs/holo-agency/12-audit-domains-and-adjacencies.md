# Domaines d'audit et extensions proches

État du dépôt examiné le 19 décembre 2026. La [recherche agences](../../.orca/drops/analyse_painpoints_agences_2e_vague.md) donne des hypothèses de marché et de prix. Les capacités ci-dessous viennent du code et des documents techniques du dépôt.

## Offre d'audit à mettre en avant

| Domaine | Chemin existant | Résultat honnête | Travail d'intégration agence |
|---|---|---|---|
| RGAA assisté | `audit_url` en mode `complet` couvre le périmètre des 106 critères et renvoie un résumé avec URLs échantillonnées. `analyze` fournit les constats et preuves par critère sur chaque page. Le registre distingue 45 critères entièrement automatisables, 45 partiellement automatisables et 16 non automatisables. | Audit assisté avec revue humaine des `NeedsReview`, `NotTested` et limites de l'échantillon. Le taux se publie avec sa couverture. | Enchaîner site, pages, revue, correction et vérification sous un même compte et dossier de preuve. Voir [architecture RGAA](../architecture-audit-106-criteres.md) et [contrat MCP](../../rgaa-rs/crates/rgaa-mcp/src/server.rs). |
| RGESN | Référentiel 2024 de 78 critères. `a11y.rgesn_audit` accepte une capture réseau JSON, des seuils et une déclaration facultative. Le moteur mesure un sous-ensemble des exigences. | 78 statuts renseignés avec beaucoup de « à revoir » ou « non évalué ». Aucun score global ou déclaration de conformité automatique. | Faire passer une capture Obscura au contrôle RGESN, puis guider la collecte documentaire et la confirmation humaine. Voir [ADR 0008](../adr/0008-statut-et-perimetre-du-rgesn.md). |
| SEO, AEO et GEO | `rgaa-seo` possède 165 contrôles versionnés, dont 138 évalués par ce moteur, 17 existants ailleurs et 10 croisés avec RGAA. `seo.evaluate` travaille sur un instantané figé. `seo.collect_performance` interroge PSI et CrUX. | Verdicts par contrôle et comptes par famille, sans score global. Les sections absentes rendent `non_evalue`. Les repères GEO ne doivent pas être vendus comme une conformité réglementaire. | Construire l'instantané depuis le crawl et les connecteurs autorisés, puis restituer les familles SEO, AEO, GEO et schema avec leur couverture. Voir [guide SEO](../../rgaa-rs/docs/seo/README.md). |

Le même actif web peut alimenter ces trois parcours. Une observation commune ne se transforme en verdict que dans la grille et la méthode du domaine correspondant. Les preuves, dates, versions et limites restent attachées au résultat.

L'étude agences décrit un « audit RGESN 78 critères automatisé » avec score et une obligation réglementaire générale. [L'ADR accepté](../adr/0008-statut-et-perimetre-du-rgesn.md) fixe un périmètre plus restreint et une démarche RGESN volontaire. Le parcours produit suit l'ADR et le code. De même, le PRD DGCCRF mentionne une grille de 30 contrôles, mais la recherche dans les crates et plugins ne révèle pas de moteur DGCCRF intégré.

## Extensions tirées de la recherche agences

| Opportunité | Réutilisation démontrée | Manque principal | Priorité d'intégration |
|---|---|---|---|
| Performance contractuelle | Capture réseau, `rgaa-audit-performance`, PSI/CrUX et signaux RGESN/SEO. | Baseline contractuelle, seuils acceptés, historique avant/après et attribution des régressions. | **1.** Ajouter une vue de preuve et de comparaison au rapport agence. Aucun nouveau scanner requis pour une première version. |
| Bulletin de sécurité passive | `rgaa-audit-securite` et plugin `rgaa-secu` existent. | Dossier client et suivi des changements, avec limites explicites du contrôle de surface. | **2.** Ajouter une section de dossier, sans promettre de pentest. |
| Délivrabilité email | `rgaa-audit-delivrabilite` et plugin `rgaa-deliv` existent. | Rattacher domaines émetteurs et preuves DNS au compte, puis suivre les écarts. | **3.** Module facultatif lorsque l'agence gère les campagnes du client. |
| E-commerce DGCCRF | Crawl, DOM, capture, SEO des fiches produits et compte client sont réutilisables. | La grille de 30 contrôles du PRD, validation juridique, pages et tunnel de commande, tests métier. Aucun moteur DGCCRF trouvé dans le dépôt. | **4.** Meilleur nouveau domaine web à étudier, mais plus gros chantier qu'un assemblage de rapports. |
| Droits des assets embarqués | Crawl d'images, OCR et métadonnées peuvent fournir des indices. | Licences, contrats et connecteurs DAM hors site. | Plus tard. Démarrer par un inventaire sans verdict juridique si un client le demande. |
| Provenance IA, influence et social | Preuves horodatées et dossier peuvent servir. | Assets hors site, C2PA et API sociales. | Après validation de la demande et des collecteurs. |
| RGPD hors cookies | Les contrôles de traceurs existent. | Registres et documents organisationnels hors crawl. | Ne pas créer de domaine autonome depuis les seuls signaux web. |

Cette priorité classe **l'effort d'intégration technique**, pas le score commercial de l'étude. L'e-commerce DGCCRF reste premier dans la recherche de marché, mais nécessite une nouvelle grille et une revue juridique. La performance est la première amélioration livrable avec les mesures déjà collectées.

## Premier scénario transversal à tester

Sur un site de démonstration, lancer `audit_url` en mode complet, analyser les pages échantillonnées et enregistrer les points à revoir. Reprendre la même URL avec une capture réseau pour RGESN, puis construire un instantané SEO en indiquant les sections réellement collectées. Présenter trois dossiers séparés au compte client avec un récapitulatif des preuves communes. Enfin, mesurer une régression de performance entre deux passages. La recette échoue si elle affiche une conformité RGESN globale, un score GEO réglementaire, un `Pass` automatique sur un critère RGAA manuel ou une donnée SEO absente comme un échec.
