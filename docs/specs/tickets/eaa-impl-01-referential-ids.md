# IMPL-EAA-01 — Propager les identifiants qualifiés EAA

- **Type** : implementation
- **Statut** : done
- **GitHub** : [#813](https://github.com/hacienda-1/Holo-RGAA/issues/813)
- **Bloqué par** : F-REF-1 / C-2 (socle commun), lancement M1 selon la feuille de route
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Étendre le chemin commun des identifiants qualifiés afin que `eaa:<id>` traverse catalogue, citation, capture, résultat, bundle et export, en conservant la lecture historique des identifiants `rgaa:` et `rgesn:`. Ne pas ajouter d'exception EAA à chaque consommateur.

## Acceptation

- `QualifiedId` accepte le référentiel EAA avec validation canonique; les préfixes inconnus et identifiants mal formés restent rejetés.
- Sérialisation, désérialisation, citations et wire IDs conservent leur forme et la compatibilité existantes.
- Les tests ciblés couvrent parsing valide/invalide et round-trip des trois référentiels.

## Avancement

- `KNOWN_REFERENTIALS` inclut maintenant `eaa` dans `rgaa-core/src/qualified_id.rs`; le parseur commun peut donc reconnaître `eaa:<id>`.
- Tests ciblés ajoutés (`eaa_parsing_is_canonical`, `malformed_and_unknown_eaa_references_have_typed_errors`, `eaa_serde_round_trip_preserves_qualified_spelling`) et couverts par la suite vérifiée ci-dessous.
- Vérification : `cargo fmt -p rgaa-core --check` et `cargo nextest run -p rgaa-core --no-fail-fast` passent (208 tests).
