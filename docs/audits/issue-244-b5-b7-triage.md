# Issue #244 — vérification de B5, B6 et B7

Vérification sur `origin/master` (28 décembre 2026). Cette tranche ne change pas
les décisions produit encore ouvertes dans #244.

| Point | État sur master | Vérification |
|---|---|---|
| B5 — rattachements axe → RGAA | Partiellement traité ; aucun nouveau rattachement modifié ici. | `AxeMapper` lit le registre unique `rgaa-core/data/rgaa-4.1.2/mechanisms.toml` et ne génère des résultats que pour les critères qui y sont déclarés (`rgaa-rules/src/axe_mapper.rs`, `build_rgaa_to_axe_map`). Les règles partagées entre plusieurs critères restent partagées dans le registre ; décider si ces rattachements sont justes demande une validation fonctionnelle. Les règles axe sans rattachement RGAA ne créent pas de résultat. Les tests `every_mapped_rule_name_is_a_real_axe_rule_id`, `criterion_without_a_real_axe_rule_is_absent_from_the_results`, `coverage_lists_account_for_every_criterion_carrying_axe_rules` et `the_harvest_widened_deterministic_coverage` couvrent l’existence des règles et la couverture déclarée, pas la pertinence de chaque rattachement. |
| B6 — critères non applicables | Vérifié : décision calculée par page, puis agrégée au niveau du site. | `assemble_page_audit` applique les détecteurs N/A à chaque page (`rgaa-orchestrator/src/pipeline.rs`, autour de `mark_deterministically_not_applicable`). `aggregate_site_compliance` regroupe les statuts d’un même critère sur les pages : Fail/Error sur une page le rend non conforme ; Pass/N/A est conforme si au moins une page est Pass ; N/A partout est exclu du taux ; les statuts non résolus empêchent un état complet. Les tests `deterministic_na_updates_verified_status_without_replacing_model_prediction`, `deterministic_na_fills_a_missing_automatic_verdict` et `site_state_is_incomplete_until_every_applicable_test_is_decided` couvrent ces règles. |
| B7 — skill `/criteria` | Corrigé sur master par le générateur et son contrat de plugin. | `rgaa-rs/plugins/rgaa-consultant/scripts/gen-criteria-skill.py` construit le skill et ses tableaux à partir des données embarquées RGAA 4.1.2 et de `engine_plan.json`. `plugin-contract.sh` exécute le générateur en mode `--check` et échoue en cas de dérive. Le correctif est arrivé avec `fix(plugins,linter): références RGAA fausses — catalogue généré depuis les données officielles` (PR #422). |

La décision produit transmise pour B2 est appliquée dans cette PR : pour
RGAA 4.1, tout critère `NotTested` rétrograde l’état global à `non conforme`,
y compris dans une agrégation multi-pages. Hors cette rétrogradation, l’état
multi-pages reprend celui de `rgaa-report::compute_metrics` au lieu de
réimplémenter les seuils 100/50. Les tests vérifient un site complet contre la
politique mono-page et le cas `NotTested`.

Cette vérification n’établit pas la validité fonctionnelle de chaque lien axe
vers critère : B5 reste partiellement ouvert sur ce point. B6 et B7 ne
nécessitent pas de correction supplémentaire sur master.
