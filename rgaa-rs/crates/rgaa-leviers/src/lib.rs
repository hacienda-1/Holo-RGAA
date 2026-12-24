mod proposition;

pub use proposition::{
    appliquer, dossier_propositions, identifiant, preparer, Contenu, Operation, Proposition, Refus,
    MAX_PROPOSITION_BYTES,
};

use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Taille maximale d'un registre de leviers.
pub const MAX_REGISTRE_BYTES: usize = 1024 * 1024;

/// Fraîcheur maximale d'une revue humaine pour l'usage opérationnel d'un levier.
/// Cette échéance est une politique produit, pas une durée fixée par le droit.
pub const FRAICHEUR_MAX_REVUE_JOURS: i64 = 365;

/// Délai d'anticipation du rappel au relecteur avant l'expiration d'une revue (#961).
pub const RAPPEL_EXPIRATION_JOURS: i64 = 30;

/// Registre versionné livré avec le moteur (les leviers restent à revoir par
/// une personne avant toute utilisation, conformément à R13).
pub const REGISTRE_TOML: &str = include_str!("../leviers.toml");

/// Charge le registre versionné livré dans le dépôt.
pub fn registre_du_depot() -> Result<Registre, ErreurChargement> {
    charger(REGISTRE_TOML)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registre {
    pub schema_version: u32,
    pub leviers: Vec<Levier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Levier {
    pub id: String,
    pub texte: String,
    pub etat: String,
    pub date: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_phrase: Option<String>,
    pub date_revue_humaine: Option<String>,
}

#[derive(Debug, Error)]
pub enum ErreurChargement {
    #[error("le registre dépasse la taille maximale de {MAX_REGISTRE_BYTES} octets")]
    TropVolumineux,
    #[error("version de schéma non prise en charge: {0}")]
    VersionInconnue(u32),
    #[error("TOML invalide: {0}")]
    Toml(#[from] toml::de::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub levier_id: Option<String>,
    pub message: &'static str,
}

/// Charge un registre TOML, après avoir borné sa taille et vérifié sa version.
#[must_use = "le registre chargé doit être traité"]
pub fn charger(toml_source: &str) -> Result<Registre, ErreurChargement> {
    if toml_source.len() > MAX_REGISTRE_BYTES {
        return Err(ErreurChargement::TropVolumineux);
    }
    let registre: Registre = toml::from_str(toml_source)?;
    if registre.schema_version != 1 {
        return Err(ErreurChargement::VersionInconnue(registre.schema_version));
    }
    Ok(registre)
}

/// Vérifie les invariants de publication du registre.
#[must_use = "les violations doivent être corrigées avant publication"]
pub fn validate(registre: &Registre) -> Result<(), Vec<Violation>> {
    let mut violations = Vec::new();
    let mut ids = std::collections::HashSet::with_capacity(registre.leviers.len());
    let aujourd_hui = Utc::now().date_naive();

    for levier in &registre.leviers {
        let id = (!levier.id.is_empty()).then(|| levier.id.clone());
        if !ids.insert(&levier.id) {
            violations.push(Violation {
                levier_id: id.clone(),
                message: "identifiant dupliqué",
            });
        }
        if levier
            .source_phrase
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            violations.push(Violation {
                levier_id: id.clone(),
                message: "phrase source vide",
            });
        }
        if levier.source.trim().is_empty() {
            violations.push(Violation {
                levier_id: id.clone(),
                message: "source absente",
            });
        }
        if levier.texte.trim().is_empty() || levier.etat.trim().is_empty() {
            violations.push(Violation {
                levier_id: id.clone(),
                message: "texte ou état absent",
            });
        }
        let date = parse_date(&levier.date);
        if date.is_none() {
            violations.push(Violation {
                levier_id: id.clone(),
                message: "date invalide",
            });
        }
        if let Some(date_revue) = levier.date_revue_humaine.as_deref() {
            match parse_date(date_revue) {
                None => violations.push(Violation {
                    levier_id: id.clone(),
                    message: "date de revue invalide",
                }),
                Some(revue) => {
                    if date.is_some_and(|date| revue < date) {
                        violations.push(Violation {
                            levier_id: id.clone(),
                            message: "la revue précède la date du levier",
                        });
                    }
                    if revue > aujourd_hui {
                        violations.push(Violation {
                            levier_id: id.clone(),
                            message: "date de revue dans le futur",
                        });
                    }
                }
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// Motif pour lequel un levier n'est pas utilisable à une date donnée (#961).
/// Sert à afficher au consultant la raison précise du blocage, sans rien modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotifBlocage {
    /// Aucune date de revue humaine valide n'est enregistrée.
    NonRevu,
    /// La revue est datée dans le futur.
    RevueFuture,
    /// La revue est sortie de la fenêtre de fraîcheur.
    RevueExpiree,
}

/// Date d'expiration de la revue humaine d'un levier, ou `None` si la date est
/// absente ou invalide.
#[must_use]
pub fn expiration_revue(levier: &Levier) -> Option<NaiveDate> {
    levier
        .date_revue_humaine
        .as_deref()
        .and_then(parse_date)
        .map(|date| date + chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64))
}

/// Motif de blocage d'un levier à `now`, ou `None` s'il est utilisable.
#[must_use]
pub fn motif_blocage(levier: &Levier, now: NaiveDate) -> Option<MotifBlocage> {
    let Some(date_revue) = levier.date_revue_humaine.as_deref().and_then(parse_date) else {
        return Some(MotifBlocage::NonRevu);
    };
    if date_revue > now {
        return Some(MotifBlocage::RevueFuture);
    }
    if now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64) > date_revue {
        return Some(MotifBlocage::RevueExpiree);
    }
    None
}

/// Retourne les leviers relus par un humain dans la fenêtre de fraîcheur
/// opérationnelle à la date demandée.
pub fn usable_levers(registre: &Registre, now: NaiveDate) -> impl Iterator<Item = &Levier> {
    let seuil_fraicheur = now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64);
    registre.leviers.iter().filter(move |levier| {
        levier
            .date_revue_humaine
            .as_deref()
            .and_then(parse_date)
            .is_some_and(|date| date <= now && date >= seuil_fraicheur)
    })
}

/// Leviers encore utilisables à `now` dont la revue expire dans les
/// [`RAPPEL_EXPIRATION_JOURS`] jours à venir : rappel au relecteur (#961).
pub fn leviers_a_rappeler(registre: &Registre, now: NaiveDate) -> impl Iterator<Item = &Levier> {
    let rappel_limite = now + chrono::Days::new(RAPPEL_EXPIRATION_JOURS as u64);
    usable_levers(registre, now).filter(move |levier| {
        expiration_revue(levier)
            .is_some_and(|expiration| expiration > now && expiration <= rappel_limite)
    })
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levier(id: &str) -> Levier {
        Levier {
            id: id.into(),
            texte: "Levier-test fictif".into(),
            etat: "levier-test".into(),
            date: "2026-01-01".into(),
            source: "https://example.invalid/levier-test".into(),
            source_phrase: None,
            date_revue_humaine: Some("2026-01-02".into()),
        }
    }

    fn registre(leviers: Vec<Levier>) -> Registre {
        Registre {
            schema_version: 1,
            leviers,
        }
    }

    #[test]
    fn invariants_table_driven() {
        let duplicate = levier("levier-test-duplicate");
        let valid = registre(vec![levier("levier-test-ok")]);
        let duplicate_reg = registre(vec![duplicate.clone(), duplicate.clone()]);
        let mut missing_source = levier("levier-test-source");
        missing_source.source.clear();
        let mut missing_date = levier("levier-test-date");
        missing_date.date.clear();
        let mut review_before = levier("levier-test-review-before");
        review_before.date_revue_humaine = Some("2025-12-31".into());
        let mut review_future = levier("levier-test-review-future");
        review_future.date_revue_humaine =
            Some((Utc::now().date_naive() + chrono::Days::new(1)).to_string());
        let cases = [
            ("valid", valid, false),
            ("duplicate id", duplicate_reg, true),
            ("missing source", registre(vec![missing_source]), true),
            ("missing date", registre(vec![missing_date]), true),
            ("review before date", registre(vec![review_before]), true),
            ("review in future", registre(vec![review_future]), true),
        ];
        for (name, registre, invalid) in cases {
            assert_eq!(validate(&registre).is_err(), invalid, "{name}");
        }
    }

    #[test]
    fn charge_toml_et_refuse_les_champs_inconnus() {
        let source = r#"schema_version = 1
[[leviers]]
id = "levier-test-charge"
texte = "Levier-test fictif"
etat = "levier-test"
date = "2026-01-01"
source = "https://example.invalid/levier-test"
date_revue_humaine = "2026-01-02"
"#;
        assert_eq!(
            charger(source).expect("fixture TOML valide").leviers.len(),
            1
        );
        assert!(charger(&format!("{source}inconnu = true\n")).is_err());
    }

    #[test]
    fn non_revu_et_revue_future_ne_sont_pas_utilisables() {
        let mut non_revu = levier("levier-test-non-revu");
        non_revu.date_revue_humaine = None;
        let mut revue_future = levier("levier-test-revue-future");
        revue_future.date_revue_humaine = Some("2027-01-01".into());
        let registre = registre(vec![non_revu, revue_future, levier("levier-test-revu")]);
        let utilisables: Vec<_> = usable_levers(
            &registre,
            NaiveDate::from_ymd_opt(2026, 12, 31).expect("date fixture valide"),
        )
        .collect();
        assert_eq!(
            utilisables
                .iter()
                .map(|levier| levier.id.as_str())
                .collect::<Vec<_>>(),
            ["levier-test-revu"]
        );
    }

    #[test]
    fn revue_hors_fenetre_de_fraicheur_n_est_pas_utilisable() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 31).expect("date fixture valide");
        let mut revue_expiree = levier("levier-test-revue-expiree");
        revue_expiree.date_revue_humaine =
            Some((now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64 + 1)).to_string());
        let mut revue_a_limite = levier("levier-test-revue-limite");
        revue_a_limite.date_revue_humaine =
            Some((now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64)).to_string());
        let registre = registre(vec![revue_expiree, revue_a_limite]);

        let utilisables: Vec<_> = usable_levers(&registre, now).collect();
        assert_eq!(
            utilisables
                .iter()
                .map(|levier| levier.id.as_str())
                .collect::<Vec<_>>(),
            ["levier-test-revue-limite"]
        );
    }

    #[test]
    fn registre_du_depot_contient_les_leviers_prd_sans_revue_humaine() {
        let registre = registre_du_depot().expect("registre livré valide");
        // Les leviers `seo-*` sont ajoutés à l'approbation humaine, donc déjà relus.
        let reglementaires: Vec<_> = registre
            .leviers
            .iter()
            .filter(|levier| !levier.id.starts_with("seo-"))
            .collect();
        assert_eq!(reglementaires.len(), 7);
        assert!(reglementaires
            .iter()
            .all(|levier| levier.date_revue_humaine.is_none()));
        assert!(registre.leviers.iter().any(|levier| {
            levier.id == "eaa-fr-l412-13" && levier.source.contains("LEGIARTI000047284913")
        }));
        assert!(registre.leviers.iter().any(|levier| {
            levier.id == "accessibilite-loi-2005-102-art47"
                && levier.source.contains("LEGIARTI000048050213")
        }));
        assert!(usable_levers(&registre, Utc::now().date_naive())
            .all(|levier| levier.id.starts_with("seo-")));
        assert!(validate(&registre).is_ok());
    }

    #[test]
    fn expiration_revue_suit_la_fenetre_de_fraicheur() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 31).expect("date fixture valide");
        let mut levier = levier("levier-test-expiration");
        levier.date_revue_humaine =
            Some((now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64)).to_string());
        assert_eq!(expiration_revue(&levier), Some(now));
        levier.date_revue_humaine = None;
        assert_eq!(expiration_revue(&levier), None);
        levier.date_revue_humaine = Some("date-invalide".into());
        assert_eq!(expiration_revue(&levier), None);
    }

    #[test]
    fn rappel_trente_jours_avant_expiration_sans_inclure_les_expires() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 31).expect("date fixture valide");
        let date = |jours_apres_maintenant: i64| {
            (now + chrono::Duration::days(jours_apres_maintenant)).to_string()
        };
        // Date de revue whose expiration falls `jours_avant_expiration` after `now`.
        let revue =
            |jours_avant_expiration: i64| date(jours_avant_expiration - FRAICHEUR_MAX_REVUE_JOURS);
        let mut expire = levier("levier-test-expire");
        expire.date_revue_humaine = Some(revue(-1));
        let mut dans_trente_jours = levier("levier-test-j30");
        dans_trente_jours.date_revue_humaine = Some(revue(RAPPEL_EXPIRATION_JOURS));
        let mut dans_dix_jours = levier("levier-test-j10");
        dans_dix_jours.date_revue_humaine = Some(revue(10));
        let mut trop_tot = levier("levier-test-j31");
        trop_tot.date_revue_humaine = Some(revue(RAPPEL_EXPIRATION_JOURS + 1));
        let mut non_revu = levier("levier-test-non-revu");
        non_revu.date_revue_humaine = None;
        let registre = registre(vec![
            expire,
            dans_trente_jours,
            dans_dix_jours,
            trop_tot,
            non_revu,
        ]);

        let a_rappeler: Vec<_> = leviers_a_rappeler(&registre, now)
            .map(|levier| levier.id.as_str())
            .collect();
        assert_eq!(
            a_rappeler,
            ["levier-test-j30", "levier-test-j10"],
            "seuls les leviers encore valides et expirant dans les 30 jours sont rappelés"
        );
    }

    #[test]
    fn motif_de_blocage_distingue_non_revu_futur_et_expire() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 31).expect("date fixture valide");
        let valide = levier("levier-test-valide");
        let mut non_revu = levier("levier-test-non-revu");
        non_revu.date_revue_humaine = None;
        let mut revue_future = levier("levier-test-futur");
        revue_future.date_revue_humaine = Some((now + chrono::Days::new(1)).to_string());
        let mut expire = levier("levier-test-expire");
        expire.date_revue_humaine =
            Some((now - chrono::Days::new(FRAICHEUR_MAX_REVUE_JOURS as u64 + 1)).to_string());

        assert_eq!(motif_blocage(&valide, now), None);
        assert_eq!(motif_blocage(&non_revu, now), Some(MotifBlocage::NonRevu));
        assert_eq!(
            motif_blocage(&revue_future, now),
            Some(MotifBlocage::RevueFuture)
        );
        assert_eq!(
            motif_blocage(&expire, now),
            Some(MotifBlocage::RevueExpiree)
        );
    }
}
