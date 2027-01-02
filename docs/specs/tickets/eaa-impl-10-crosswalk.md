# IMPL-EAA-10 — Crosswalk technique EAA e-commerce

- **Type** : implementation / référentiel
- **Statut** : draft (crosswalk technique vérifié sur les sources officielles; mapping incomplet, liens RGAA non prouvés, export bloqué)
- **Dépendances** : IMPL-EAA-02; revue juridique EAA-03 pour toute conclusion publiée
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Livrable

`rgaa-rs/crates/rgaa-core/data/eaa-2019-882/crosswalk-v1.toml` contient le crosswalk machine-readable `1.0.0` pour les sept exigences sélectionnées du profil e-commerce consommateur. Il enregistre les pinpoints de la directive (UE) 2019/882, les lignes exactes des tableaux ZB.4/ZB.5 d'ETSI EN 301 549 V4.1.1, les clauses citées par ces lignes, la portée conditionnelle des clauses, les contrôles métier existants, les limites de portée et l'état des liens RGAA. `rgaa-rs/crates/rgaa-core/src/eaa.rs` fournit le chargeur typé et les contrôles de cohérence associés.

## Lecture du mapping

- ZB.4 lignes 1 à 10 couvrent les exigences générales III(a) à III(d); ZB.5 lignes 10 à 12 couvrent les exigences e-commerce IV(g)(i) à (iii). Les listes de clauses reproduisent exactement la colonne « Clause(s) of the present document » des lignes concernées.
- Les clauses EN sont des références reproduites dans les lignes Annex ZB, pas une déclaration d'applicabilité : les préconditions d'auto-portée de l'EN 301 549 V4.1.1 (modes de fonctionnement, fonctionnalité fermée, conversion, types d'artefact web / document non web / logiciel non web, existence de documentation ou de services de relais) et les faits du service doivent être examinés. Chaque exigence porte désormais une portée conditionnelle explicite, et les sept lignes III(b) portent chacune la leur.
- La ligne ZB.4 1 (III(a)) renvoie dynamiquement aux clauses des tableaux ZB.1 à ZB.3 applicables aux produits, services et informations au sens ICT; elle ne donne pas une liste fixe de clauses pour le profil service.
- Aucun lien RGAA n'est déclaré prouvé. Les clauses web d'EN V4.1.1 s'alignent sur WCAG 2.2 (cf. 9.0), alors que le catalogue RGAA présent est basé sur WCAG 2.1; les exigences de service et de produits ont aussi une portée plus large que des critères isolés. Les correspondances par thème ne suffisent pas.
- Pages officielles vérifiées : OJ L 151 du 7 juin 2019, Annexe I Section III pp. 102–103 (III(a), (b)(i)–(v) p. 102; (b)(vi)–(vii), (c), (d) p. 103) et Section IV(g) p. 104. Une note antérieure du brouillon indiquait « pp. 101–102 » et « p. 103 » (décalage d'une page); les pinpoints du crosswalk ont été corrigés d'après le PDF officiel de l'OJ. Pages imprimées ETSI : ZB.4 pp. 267–269; ZB.5 pp. 270–273, dont les lignes e-commerce 10–12 à la p. 273.
- Deux anomalies typographiques de la publication ETSI sont conservées telles qu'imprimées, sans normalisation ni extrapolation : le jeton `10.1,1.` à la ligne ZB.4 5 (b)(iv), et l'emphase `4.2.12` à la ligne ZB.5 12 (g)(iii) (la clause normative 4.2 s'arrête à 4.2.11 « Privacy »; aucune clause de substitution n'est présumée).

## Gate et limites

Les sept exigences restent `incomplete`, le statut de lien RGAA reste `unproved` avec `rgaa_links = []`, et le profil conserve `readiness = "blocked_incomplete_technical_mapping"` avec `dossier_output_allowed = false`. Le fichier ne conclut ni à l'applicabilité pour un opérateur, ni à la conformité, ni à une présomption (`legal_effect = "not_assessed"`, `conformity_or_presumption_claimed = false`, `presumption_claimed = false` sur EN V4.1.1, aucune citation JOUE de la norme n'étant établie). La revue des clauses conditionnelles, des preuves, des catégories de produits, des documents non-web, des fournisseurs et de l'avis juridique EAA-03 reste à effectuer.

### Blocages exacts d'une cartographie complète

1. **III(a)** : les produits utilisés pour fournir le service, leur catégorie, les exigences applicables des sections I/II et les clauses dynamiques ZB.1–ZB.3 ne sont pas inventoriés; l'évaluation produit est hors moteur et l'inventaire ne mesure pas le produit.
2. **III(b)(i)–(vii)** : les sept sous-exigences et les artefacts concernés (web, documents non-web, logiciels non-web) doivent être inventoriés pour trancher les préconditions 4.2/5.x/9/10/11/12.2/12.3/13.1; le jeton imprimé `10.1,1.` doit être confirmé; les preuves par sous-point et la correspondance RGAA (WCAG 2.1 vs 2.2) manquent.
3. **III(c)** : inventaire complet sites/applications en ligne associées/applications mobiles avec arbitrage clause 9 vs clause 11 (et absence de clause 10 pour les documents non-web), complétude des parcours et preuves; aucun jeu RGAA complet vérifié.
4. **III(d)** : disponibilité des services d'assistance, canaux et responsabilités à établir; préconditions de 11.5.2, 12.3 et 13.1; aucun jeu RGAA pour les canaux d'assistance et la compatibilité avec les aides techniques.
5. **IV(g)(i)** : responsabilité de l'opérateur économique fournisseur de l'information à tracer offre par offre; portée digitale de 12.1/12.2/12.3 et 5.4; autres normes harmonisées potentielles pour des catégories d'information spécifiques; la substance et la provenance ne relèvent pas des critères RGAA.
6. **IV(g)(ii)** : frontière service/produit pour l'identification, la sécurité et le paiement; précondition de fonctionnalité fermée de 5.1; étapes authentifiées et prestataires tiers sous mandat; responsabilité et couverture RGAA de cette frontière non établies.
7. **IV(g)(iii)** : inventaire des méthodes d'identification, signatures électroniques, services de paiement et fournisseurs; emphase imprimée `4.2.12` sans clause normative correspondante (confirmation officielle requise); preuves fournisseur et interopérabilité avec les aides techniques.

Blocages transversaux : aucune équivalence RGAA/WCAG démontrée (RGAA WCAG 2.1 vs EN WCAG 2.2), aucune décision d'applicabilité/exemption (`state = "to_establish"`), aucune citation JOUE d'EN 301 549 V4.1.1 au titre de l'EAA donc aucune présomption, mécanisme conditionnel de l'Annexe I Section VII non activé faute de fonction documentée non couverte par les Sections I–VI, et aucun résultat de mesure/preuve rattaché aux contrôles métier.

## Validation et contrôles

Le chargeur typé (`#[serde(deny_unknown_fields)]`) rejette les clés TOML inconnues et vérifie : l'identité/version du profil, les sources épinglées (dont `eu-eaa-2019-882` et `en-301-549-v4-1-1` avec `legal_effect = "not_assessed"`), la cohérence pinpoint/tableau Annex ZB et pages OJ L 151, les pages imprimées de la version épinglée, l'absence de doublon de lignes ou d'emphase, le rattachement des clauses et portées conditionnelles par ligne, la couverture d'emphase par une clause citée, la cohérence du statut RGAA et des liens (aucun lien si `unproved`, lien obligatoire si `proven`), l'égalité des contrôles avec le profil et les contrôles métier enregistrés, ainsi que l'impossibilité de déclarer `complete` sans liens RGAA prouvés ou exclusion moteur justifiée. Le gate `validate_for_technical_dossier` et `dossier_output_allowed = false` restent inchangés. Ces contrôles établissent la cohérence interne et l'exactitude vérifiée des données, pas leur véracité juridique ni l'applicabilité à un opérateur.

## Sources primaires consultées

- [Directive (UE) 2019/882, EUR-Lex](https://eur-lex.europa.eu/eli/dir/2019/882/oj) — OJ L 151 du 7 juin 2019, pp. 70–115 (texte officiel vérifié sur la pagination de l'OJ).
- [ETSI EN 301 549 V4.1.1 (2026-09), PDF officiel](https://www.etsi.org/deliver/etsi_en/301500_301599/301549/04.01.01_60/en_301549v040101p.pdf) — Annex ZB.4/ZB.5 et clauses normatives 4.2, 5, 9, 10, 11, 12, 13.

## Vérification

- Crosswalk relu contre les lignes ZB.4/ZB.5 du PDF officiel ETSI, les clauses normatives correspondantes et l'Annexe I de la directive dans l'OJ L 151; pinpoints de pages corrigés.
- `cargo fmt --check -p rgaa-core`, `cargo clippy -p rgaa-core --all-targets`, `cargo nextest run -p rgaa-core` : 306 tests réussis, 0 échec, dont les tests de correspondance exacte des clauses, de portée conditionnelle, de rattachement des contrôles, de maintien du gate et de rejet des données incohérentes.
