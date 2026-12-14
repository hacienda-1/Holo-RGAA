# IMPL-EAA-10 — Crosswalk technique EAA e-commerce

- **Type** : implementation / référentiel
- **Statut** : draft (crosswalk documenté; liens RGAA incomplets)
- **Dépendances** : IMPL-EAA-02; revue juridique EAA-03 pour toute conclusion publiée
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Livrable

`rgaa-rs/crates/rgaa-core/data/eaa-2019-882/crosswalk-v1.toml` contient le crosswalk machine-readable `1.0.0` pour les sept exigences sélectionnées du profil e-commerce consommateur. Il enregistre les pinpoints de la directive (UE) 2019/882, les lignes exactes des tableaux ZB.4/ZB.5 d'ETSI EN 301 549 V4.1.1, les clauses citées par ces lignes, les contrôles métier existants, les limites de portée et l'état des liens RGAA.

## Lecture du mapping

- ZB.4 lignes 1 à 10 couvrent les exigences générales III(a) à III(d); ZB.5 lignes 10 à 12 couvrent les exigences e-commerce IV(g)(i) à (iii).
- Les clauses EN sont les références reproduites dans les lignes Annex ZB. Une liste large de clauses ne rend pas chaque clause applicable : ses conditions d'auto-portée et les faits du service doivent être examinés.
- La ligne ZB.4 1 (III(a)) renvoie dynamiquement aux clauses des tableaux ZB.1 à ZB.3 applicables aux produits inventoriés; elle ne donne pas une liste fixe de clauses pour le profil service.
- Aucun lien RGAA n'est déclaré prouvé. Les clauses web d'EN V4.1.1 s'alignent sur WCAG 2.2 alors que le catalogue RGAA présent est basé sur WCAG 2.1; les exigences de service et de produits ont aussi une portée plus large que des critères isolés. Les correspondances par thème ne suffisent pas.
- Pages PDF ETSI utilisées : ZB.4 pages imprimées 267–269; ZB.5 pages imprimées 270–273, dont les lignes e-commerce 10–12 à la page 273. Pinpoints Directive : Annexe I, Section III, pp. 101–102; Section IV(g), p. 103 dans OJ L 151.

## Gate et limites

Les sept exigences restent `incomplete`, le statut de lien RGAA reste `unproved`, et le profil conserve `readiness = "blocked_incomplete_technical_mapping"` avec `dossier_output_allowed = false`. Le fichier ne conclut ni à l'applicabilité pour un opérateur, ni à la conformité, ni à une présomption. La revue des clauses conditionnelles, des preuves, des catégories de produits, des documents non-web et des fournisseurs reste à effectuer.

Le chargeur typé rejette désormais les clés TOML inconnues. Il vérifie aussi les doublons et rattachements entre lignes Annex ZB, clauses par ligne et portées conditionnelles; une clause mise en emphase doit être couverte par une clause EN référencée. Les champs optionnels de pages et d'effet juridique d'une source, lorsqu'ils sont présents, ne peuvent pas être vides. Ces contrôles établissent la cohérence interne des données, pas leur véracité dans la norme. Aucun test n'a été exécuté pour cette révision.

Les rendus HTML et PDF incluent maintenant, par exigence, l'identifiant/version, le rôle, l'URL et les pages de la source juridique ainsi que de la référence technique ETSI. Le ZIP embarque `crosswalk.json`. Les correspondances RGAA restent explicitement non prouvées.

## Sources primaires consultées

- [Directive (UE) 2019/882, EUR-Lex](https://eur-lex.europa.eu/eli/dir/2019/882/oj)
- [ETSI EN 301 549 V4.1.1 (2026-09), PDF officiel](https://www.etsi.org/deliver/etsi_en/301500_301599/301549/04.01.01_60/en_301549v040101p.pdf)

## Vérification

- Crosswalk relu contre les lignes ZB.4/ZB.5 du PDF officiel ETSI et les exigences sélectionnées déjà enregistrées dans `profile.toml`.
- Aucun test n'a été exécuté, conformément au périmètre de la tâche.
