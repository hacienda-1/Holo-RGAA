//! Preuves canoniques et masquage avant première écriture (P2).
//!
//! Inspiré du modèle de preuves de `rgesn-audit` (ADR-001 du drop), transposé
//! sur le hachage canonique déjà présent dans le moteur
//! ([`rgaa_core::domain_observation_detail_sha256`]).
//!
//! - **empreinte de contenu** : SHA-256 de la forme canonique (clés d'objets
//!   triées récursivement), calculée **après masquage** ;
//! - **clé de comparaison** : même empreinte après retrait des champs
//!   volatils (dates, horodatages) — elle identifie « la même observation »
//!   d'un audit à l'autre.
//!
//! Le masquage porte sur les noms de champs sensibles, à tous les niveaux.
//! Un secret ne doit jamais être sérialisé dans un rapport ni dans une preuve.

use serde_json::Value;

const CHAMPS_SENSIBLES: &[&str] = &[
    "authorization",
    "cookie",
    "set-cookie",
    "proxy-authorization",
    "api-key",
    "x-api-key",
    "token",
    "access-token",
    "password",
    "secret",
];

const CHAMPS_VOLATILS: &[&str] = &[
    "date",
    "datetime",
    "horodatage",
    "timestamp",
    "reviewed_at",
    "le",
    "expire_le",
];

const REDACTE: &str = "[redacted]";

/// Masque récursivement les champs sensibles. Retourne le nombre de valeurs
/// remplacées — un appelant peut ainsi exiger qu'aucun secret ne soit resté.
pub fn masquer(valeur: &mut Value) -> usize {
    let mut comptage = 0;
    match valeur {
        Value::Object(objet) => {
            for (cle, enfant) in objet.iter_mut() {
                if CHAMPS_SENSIBLES
                    .iter()
                    .any(|sensible| cle.eq_ignore_ascii_case(sensible))
                {
                    if !enfant.is_null() {
                        *enfant = Value::String(REDACTE.to_owned());
                        comptage += 1;
                    }
                } else {
                    comptage += masquer(enfant);
                }
            }
        }
        Value::Array(elements) => {
            for enfant in elements.iter_mut() {
                comptage += masquer(enfant);
            }
        }
        _ => {}
    }
    comptage
}

fn retirer_volatils(valeur: &mut Value) {
    match valeur {
        Value::Object(objet) => {
            objet.retain(|cle, _| {
                !CHAMPS_VOLATILS
                    .iter()
                    .any(|volatil| cle.eq_ignore_ascii_case(volatil))
            });
            for enfant in objet.values_mut() {
                retirer_volatils(enfant);
            }
        }
        Value::Array(elements) => {
            for enfant in elements.iter_mut() {
                retirer_volatils(enfant);
            }
        }
        _ => {}
    }
}

/// Empreinte de contenu d'une preuve déjà masquée : `sha256:<hex>`.
/// L'ordre des clés d'objets n'influe pas sur le résultat.
#[must_use]
pub fn empreinte_contenu(valeur: &Value) -> String {
    format!(
        "sha256:{}",
        rgaa_core::domain_observation_detail_sha256(valeur)
    )
}

/// Clé de comparaison stable d'une observation : même chose, moins les champs
/// volatils. Deux passes du même service produisent la même clé même si les
/// dates diffèrent.
#[must_use]
pub fn cle_comparaison(valeur: &Value) -> String {
    let mut copie = valeur.clone();
    retirer_volatils(&mut copie);
    empreinte_contenu(&copie)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn masque_recursivement_sans_toucher_les_autres_champs() {
        let mut valeur = json!({
            "response_headers": {"Authorization": "Bearer secret", "content-type": "text/css"},
            "imbrique": [{"cookie": "session=abc", "url": "https://exemple.test"}]
        });
        assert_eq!(masquer(&mut valeur), 2);
        assert_eq!(valeur["response_headers"]["Authorization"], REDACTE);
        assert_eq!(valeur["response_headers"]["content-type"], "text/css");
        assert_eq!(valeur["imbrique"][0]["cookie"], REDACTE);
        assert_eq!(valeur["imbrique"][0]["url"], "https://exemple.test");
        assert!(!serde_json::to_string(&valeur).unwrap().contains("secret"));
    }

    #[test]
    fn lempreinte_ignore_lordre_des_cles() {
        let a = json!({"b": 2, "a": 1});
        let b = json!({"a": 1, "b": 2});
        assert_eq!(empreinte_contenu(&a), empreinte_contenu(&b));
        assert!(empreinte_contenu(&a).starts_with("sha256:"));
    }

    #[test]
    fn la_cle_de_comparaison_ignore_les_dates_pas_lempreinte() {
        let a = json!({"url": "https://exemple.test", "le": "2026-12-17"});
        let b = json!({"url": "https://exemple.test", "le": "2026-12-18"});
        assert_ne!(empreinte_contenu(&a), empreinte_contenu(&b));
        assert_eq!(cle_comparaison(&a), cle_comparaison(&b));
    }

    #[test]
    fn un_secret_change_lempreinte_apres_masquage() {
        let a = json!({"authorization": "aaa"});
        let b = json!({"authorization": "bbb"});
        let (mut a_masque, mut b_masque) = (a.clone(), b.clone());
        masquer(&mut a_masque);
        masquer(&mut b_masque);
        assert_eq!(empreinte_contenu(&a_masque), empreinte_contenu(&b_masque));
        assert_ne!(empreinte_contenu(&a), empreinte_contenu(&b));
    }
}
