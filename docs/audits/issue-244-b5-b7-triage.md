# Issue #244 — vérification de B5, B6 et B7

Vérification sur `origin/master` (28 décembre 2026). Cette tranche ne change pas
les décisions produit encore ouvertes dans #244.

| Point | État sur master | Vérification |
|---|---|---|
| B5 — rattachements axe → RGAA | Un vrai bug corrigé ici ; le reste est déjà traité ou relève d'un jugement. | Corrigé : `region` et `landmark-one-main` faisaient échouer 12.1 et 12.4, qui portent sur un ensemble de pages ; `axe-12-1` et `axe-12-4` sont plafonnés à `review` (test `a_landmark_violation_never_fails_a_page_set_criterion`). Déjà corrigé sur master : `image-alt` n'est plus rattaché qu'à 1.1 et 1.2 (retrait de 1.5, 1.6, 10.2, 10.9, 13.5, gardé par `registry_verdict_regression.rs`) ; `tabindex` est rattaché à 12.8 et `landmark-one-main` à 9.1/12.x. Les rattachements partagés restants (`region` sur 9.1 et 12.6) sont conservés. La taille de la sortie d'`analyze` n'a pas été vérifiée. |
| B6 — critères non applicables | Vérifié : décision calculée par page, puis agrégée au niveau du site. | `assemble_page_audit` applique les détecteurs N/A à chaque page (`rgaa-orchestrator/src/pipeline.rs`, autour de `mark_deterministically_not_applicable`). `aggregate_site_compliance` regroupe les statuts d’un même critère sur les pages : Fail/Error sur une page le rend non conforme ; Pass/N/A est conforme si au moins une page est Pass ; N/A partout est exclu du taux ; les statuts non résolus empêchent un état complet. Les tests `deterministic_na_updates_verified_status_without_replacing_model_prediction`, `deterministic_na_fills_a_missing_automatic_verdict` et `site_state_is_incomplete_until_every_applicable_test_is_decided` couvrent ces règles. |
| B7 — skill `/criteria` | Corrigé sur master par le générateur et son contrat de plugin. | `rgaa-rs/plugins/rgaa-consultant/scripts/gen-criteria-skill.py` construit le skill et ses tableaux à partir des données embarquées RGAA 4.1.2 et de `engine_plan.json`. `plugin-contract.sh` exécute le générateur en mode `--check` et échoue en cas de dérive. Le correctif est arrivé avec `fix(plugins,linter): références RGAA fausses — catalogue généré depuis les données officielles` (PR #422). |

La décision produit transmise pour B2 est appliquée dans cette PR : pour
RGAA 4.1, tout critère `NotTested` rétrograde l’état global à `non conforme`,
y compris dans une agrégation multi-pages. Hors cette rétrogradation, l’état
multi-pages reprend celui de `rgaa-report::compute_metrics` au lieu de
réimplémenter les seuils 100/50. Les tests vérifient un site complet contre la
politique mono-page et le cas `NotTested`.

Cette vérification n’établit pas la validité fonctionnelle de chaque lien axe
vers critère. B6 et B7 ne nécessitent pas de correction supplémentaire sur master.
