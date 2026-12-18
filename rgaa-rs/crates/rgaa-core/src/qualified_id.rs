//! Identifiant d'un élément dans un référentiel connu.

use std::{borrow::Cow, fmt, str::FromStr};

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// Préfixes reconnus. `rgesn` est réservé ; aucun critère RGESN n'est défini ici.
pub const KNOWN_REFERENTIALS: &[&str] = &["rgaa", "rgesn", "eaa"];

/// Référence qualifiée, affichée sous la forme `referentiel:identifiant`.
///
/// Un identifiant sans préfixe est lu comme `rgaa:` : les identifiants historiques (`1.1.1`)
/// restent valides. Le préfixe est sensible à la casse et en minuscules (`RGAA:1.1.1` est
/// refusé comme préfixe inconnu).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualifiedId {
    referential: String,
    id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum QualifiedIdError {
    #[error("unknown referential prefix: {0}")]
    UnknownReferential(String),
    #[error("referential prefix is empty")]
    EmptyReferential,
    #[error("identifier is empty")]
    EmptyIdentifier,
    #[error("invalid character in qualified identifier")]
    InvalidCharacter,
}

impl QualifiedId {
    pub fn referential(&self) -> &str {
        &self.referential
    }
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Wire spelling used by legacy Finding outputs: bare for RGAA, qualified otherwise.
    #[must_use]
    pub fn finding_wire_id(&self) -> Cow<'_, str> {
        if self.referential == "rgaa" {
            Cow::Borrowed(&self.id)
        } else {
            Cow::Owned(self.to_string())
        }
    }
}

impl FromStr for QualifiedId {
    type Err = QualifiedIdError;

    /// Lit `referentiel:identifiant` ou, sans préfixe, un identifiant `rgaa:`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (referential, id) = match value.split_once(':') {
            Some(("", _)) => return Err(QualifiedIdError::EmptyReferential),
            Some((referential, id)) => (referential, id),
            None => ("rgaa", value),
        };
        if id.is_empty() {
            return Err(QualifiedIdError::EmptyIdentifier);
        }
        if !KNOWN_REFERENTIALS.contains(&referential) {
            return Err(QualifiedIdError::UnknownReferential(referential.to_owned()));
        }
        // Safe identifiers use ASCII letters, digits, dots, underscores and hyphens only.
        if !referential.bytes().all(|b| b.is_ascii_alphanumeric())
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(QualifiedIdError::InvalidCharacter);
        }
        Ok(Self {
            referential: referential.to_owned(),
            id: id.to_owned(),
        })
    }
}

impl QualifiedId {
    /// Construit la liste d'identifiants `rgaa:` servie par un plugin ou un
    /// mécanisme, depuis des identifiants statiques écrits dans le code.
    ///
    /// # Panics
    /// Si un identifiant est invalide : ces listes sont écrites par les
    /// développeurs, pas lues d'une entrée utilisateur — un identifiant qui ne
    /// parse pas est un bug, pas une erreur à gérer.
    #[must_use]
    pub fn rgaa_tests(ids: &[&'static str]) -> Vec<Self> {
        ids.iter()
            .map(|id| {
                id.parse().unwrap_or_else(|error| {
                    panic!("identifiant de test rgaa invalide : {id:?} ({error:?})")
                })
            })
            .collect()
    }
}

/// La syntaxe d'un identifiant qualifié, **sans** la porte du référentiel
/// connu : forme `referentiel:identifiant`, ou identifiant nu (`1.1.1`) lu
/// comme un identifiant `rgaa:` — cohérent avec [`QualifiedId::from_str`].
/// Le préfixe, quand il existe, est alphanumérique et l'identifiant en
/// `[A-Za-z0-9._-]`.
///
/// Séparée de [`QualifiedId::from_str`] pour les chemins qui valident la
/// forme d'un identifiant d'un référentiel *chargé depuis des données* dont
/// l'enregistrement côté moteur ([`KNOWN_REFERENTIALS`]) est un pas séparé.
#[must_use]
pub fn est_syntaxiquement_valide(value: &str) -> bool {
    match value.split_once(':') {
        None => {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        }
        Some(("", _)) => false,
        Some((referential, id)) => {
            !id.is_empty()
                && referential.bytes().all(|b| b.is_ascii_alphanumeric())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        }
    }
}

/// Serde pour un champ `Vec<QualifiedId>` qui doit garder le format wire
/// historique : identifiant RGAA nu (`"1.1.1"`), autre référentiel qualifié
/// (`"rgesn:2.1"`). La lecture accepte les deux graphies pour RGAA et refuse
/// explicitement un préfixe inconnu (ticket #609).
pub mod wire_vec {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::QualifiedId;

    pub fn serialize<S: Serializer>(ids: &[QualifiedId], serializer: S) -> Result<S::Ok, S::Error> {
        ids.iter()
            .map(|id| id.finding_wire_id().into_owned())
            .collect::<Vec<String>>()
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<QualifiedId>, D::Error> {
        Vec::<QualifiedId>::deserialize(deserializer)
    }
}

impl schemars::JsonSchema for QualifiedId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("QualifiedId")
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed(concat!(module_path!(), "::QualifiedId"))
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^([a-z][a-z0-9]*:)?[A-Za-z0-9._-]+$",
            "examples": ["1.1.1", "rgesn:2.1"]
        })
    }
}

impl fmt::Display for QualifiedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.referential, self.id)
    }
}

impl Serialize for QualifiedId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Les erreurs de lecture serde sont des messages texte (`QualifiedIdError` via `Display`) ;
/// les variantes typées ne sont disponibles qu'avec `str::parse`.
impl<'de> Deserialize<'de> for QualifiedId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_and_serialization_are_canonical_and_ordered() {
        let cases = [
            ("1.1.1", "rgaa:1.1.1"),
            ("rgaa:1.1.1", "rgaa:1.1.1"),
            ("rgesn:2.1", "rgesn:2.1"),
        ];
        for (input, expected) in cases {
            let parsed: QualifiedId = input.parse().unwrap();
            assert_eq!(parsed.to_string(), expected);
            assert_eq!(
                serde_json::to_string(&parsed).unwrap(),
                format!("\"{expected}\"")
            );
        }
        let bare: QualifiedId = serde_json::from_str("\"1.1.1\"").unwrap();
        let qualified: QualifiedId = serde_json::from_str("\"rgaa:1.1.1\"").unwrap();
        assert_eq!(bare, qualified);
        assert_eq!(bare.cmp(&qualified), std::cmp::Ordering::Equal);
        assert!(bare < "rgesn:2.1".parse().unwrap());
    }

    #[test]
    fn invalid_references_have_typed_errors() {
        let cases = [
            (
                "unknown:1",
                QualifiedIdError::UnknownReferential("unknown".into()),
            ),
            ("", QualifiedIdError::EmptyIdentifier),
            (":1", QualifiedIdError::EmptyReferential),
            ("rgaa:bad/id", QualifiedIdError::InvalidCharacter),
            (
                "RGAA:1.1.1",
                QualifiedIdError::UnknownReferential("RGAA".into()),
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(input.parse::<QualifiedId>(), Err(expected));
        }
    }

    #[test]
    fn eaa_parsing_is_canonical() {
        let parsed: QualifiedId = "eaa:9.1.2".parse().unwrap();

        assert_eq!(parsed.referential(), "eaa");
        assert_eq!(parsed.id(), "9.1.2");
        assert_eq!(parsed.to_string(), "eaa:9.1.2");
    }

    #[test]
    fn malformed_and_unknown_eaa_references_have_typed_errors() {
        let cases = [
            ("eaa:", QualifiedIdError::EmptyIdentifier),
            ("eaa:9/1", QualifiedIdError::InvalidCharacter),
            (
                "unknown:9.1.2",
                QualifiedIdError::UnknownReferential("unknown".into()),
            ),
        ];

        for (input, expected) in cases {
            assert_eq!(input.parse::<QualifiedId>(), Err(expected));
        }
    }

    #[test]
    fn eaa_serde_round_trip_preserves_qualified_spelling() {
        let parsed: QualifiedId = "eaa:9.1.2".parse().unwrap();
        let serialized = serde_json::to_string(&parsed).unwrap();

        assert_eq!(serialized, r#""eaa:9.1.2""#);
        let deserialized: QualifiedId = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized, parsed);
    }
}
