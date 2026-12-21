# Wayfinder Spec — capacités avancées production-ready

Parent : [Wayfinder Map globale #1041](https://github.com/hacienda-1/Holo-RGAA/issues/1041)

Cette spécification verrouille les capacités confirmées dans le périmètre produit : AEO/GEO, EAA juridique, écritures connecteurs, remédiation automatique, connecteur ChatGPT, campagnes multi-domaines et déclarations automatiques.

## Principes communs

- aucune preuve absente n’est transformée en succès ;
- chaque résultat porte référentiel, version, périmètre, source, date et hash de preuve ;
- chaque action sensible porte identité, organisation, compte, actif, scope et idempotency key ;
- les domaines RGAA, SEO/AEO, RGESN, EAA, sécurité et performance restent séparés ;
- toute décision publiée est réversible ou réouvrable ;
- les erreurs, exclusions et données manquantes restent visibles ;
- les profils et autorisations sont contrôlés avant l’exécution.

## AEO/GEO

Deux métriques séparées :

- `technical_readiness_score` ;
- `observed_visibility_score`.

Le score est ventilé par assistant, modèle, langue, pays, région, intention et date. Les entrées absentes sont `non_evalue`, jamais `Pass`. Les prompts, réponses, modèles, dates et empreintes sont conservés. Aucun score AEO/GEO ne modifie le score RGAA.

## EAA juridique

Le système automatise le mapping, l’applicabilité, la génération du dossier et la proposition de conclusion à partir de sources juridiques versionnées par pays et date d’effet. La publication d’une conclusion opposable nécessite une approbation/signature habilitée. Une modification de preuve, de mapping ou de source réouvre automatiquement le dossier.

## Connecteurs en écriture

Les écritures sont limitées à une allowlist de systèmes et d’actions. Toute écriture exige : OAuth/token scoped, compte/actif résolus, dry-run, confirmation, idempotency key, journal, expiration, révocation et rollback ou compensation. Les écritures destructives, DNS, facturation et suppressions massives sont hors première release.

## Remédiation automatique

La génération est automatique, l’application passe par branche/PR, diff, tests et validation. L’auto-application est limitée à une allowlist de corrections déterministes et réversibles. Les corrections métier, visuelles, JavaScript complexes et éditoriales restent des propositions.

## Connecteur ChatGPT

Le contrat cible est un serveur MCP HTTP distant authentifié, avec OAuth 2.1 ou mécanisme équivalent, rotation/révocation, profils par persona, scopes organisation/compte/actif et tests d’isolation. Le support ChatGPT ne peut pas être déduit du package Claude Desktop.

## Campagnes multi-domaines

Une campagne conserve les audits par URL, les scores par domaine, les observations regroupées, les doublons, les erreurs, les exclusions, la couverture par référentiel et un score exécutif explicable. Les poids sont configurables et affichés. Le score exécutif ne constitue jamais une déclaration réglementaire.

Poids de référence initiaux : RGAA 40 %, sécurité 15 %, performance 15 %, SEO/AEO 15 %, RGESN 10 %, EAA 5 %.

## Déclarations automatiques

Les rapports RGAA, EAA, RGESN, SEO/AEO et campagne peuvent être générés automatiquement. La publication exige : référentiel versionné, couverture suffisante, preuves présentes, critères humains validés, absence d’erreur bloquante, aucune réouverture, actif confirmé et signataire habilité. Chaque déclaration possède ID, version, date, hash, périmètre, exclusions, signataire, expiration et révocation.

## Garde de production

Chaque capacité doit être validée par :

1. tests unitaires et contractuels ;
2. tests d’intégration API/MCP/CLI ;
3. tests tenant et autorisation négatifs ;
4. tests de reprise/idempotence ;
5. tests de charge adaptés ;
6. smoke test client si la capacité est exposée à un persona ;
7. preuve de réouverture/révocation ;
8. documentation opérateur et rollback.

