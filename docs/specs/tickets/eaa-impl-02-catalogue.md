# IMPL-EAA-02 — Ajouter le référentiel et le profil e-commerce

- **Type** : implementation
- **Statut** : done (profil draft, non publiable)
- **GitHub** : [#814](https://github.com/hacienda-1/Holo-RGAA/issues/814)
- **Bloqué par** : IMPL-EAA-01; avis juridique IMPL-EAA-03 pour tout contenu juridique publié
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Ajouter sous `rgaa-core/data/eaa-2019-882/` les exigences du profil e-commerce consommateur et leurs références. Séparer texte légal, référence technique, statut juridique de la référence, mapping de contrôles, méthode et limites. Les sources France/UE sont versionnées.

## Acceptation

- Toutes les exigences du profil sont soit reliées à des tests/contrôles valides, soit explicitement hors périmètre moteur, soit rejetées comme mapping incomplet.
- Les IDs `eaa:` sont uniques et cohérents avec les citations.
- Une vérification CI échoue si une référence est absente/inconnue ou si une exigence du profil est omise.
- Aucun statut de présomption n'est livré avant l'avis juridique IMPL-EAA-03.

## Avancement

- Données initiales ajoutées dans `rgaa-core/data/eaa-2019-882/`, avec la Section VII conditionnelle et l’information de dossier Annexe V distincte. Les entrées sont tracées vers le texte légal et ont des méthodes/contrôles, mais les références techniques ne descendent pas encore aux clauses EN ni aux critères RGAA; le profil marque donc le mapping incomplet et désactive l’export.
- `rgaa-core::EaaProfile` charge les TOML intégrés et valide le préfixe `eaa:`, l’unicité des IDs/sources, la sélection complète des exigences et les références de sources.
- Vérification : `EaaProfile::embedded()` et ses contrôles d’intégrité sont couverts par `cargo nextest run -p rgaa-core --no-fail-fast` (208 tests); la CI Cargo du dépôt les exécutera pour le crate modifié.
- Le statut `done` couvre uniquement le modèle et le contrôle d’intégrité du profil draft : les mappings restent incomplets et la revue juridique Wayfinder EAA-03 reste obligatoire avant toute publication ou conclusion.
- Le profil inclut maintenant un registre versionné de contrôles métier `EAA-C-*`, liés chacun à une exigence EAA et à une méthode/preuve attendue. La validation refuse les IDs inconnus, les contrôles rattachés à la mauvaise exigence, les doublons et les entrées incomplètes; leur présence ne termine pas le crosswalk technique.
- La section III(b) est ventilée en un contrôle introductif et des contrôles pour chacun des points (i) à (vii), selon le texte de l'annexe I. Leur présence définit des procédures de revue assistée/manuelle; elle ne signifie pas que les contrôles ont été exécutés ni que les exigences sont satisfaites. La couverture RGAA/EN reste explicitement partielle et à compléter.
- Vérification ciblée du catalogue et des invariants : 10 tests unitaires `rgaa-core::eaa::tests` passent.
