//! Proposed EAA conclusion, signatory decision and reopening rules (#1053).
//!
//! Nothing here produces an opposable conclusion: publication stays disabled
//! until legal advice is recorded (#811, decision 12).

use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{EaaProfile, EaaTechnicalOutcome};

/// Mark carried by every page and export of a proposed conclusion.
pub const MENTION_NON_OPPOSABLE: &str = "Conclusion proposée, non opposable";

/// The only jurisdiction covered by v1 (decision 11).
pub const JURIDICTION_V1: &str = "FR";

/// Whether an applicable source allows a conclusion to be proposed at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatutConclusion {
    /// No source in force for the jurisdiction and date: nothing is concluded.
    NonEvalue,
    /// Technical summary proposed to a human signatory.
    Proposee,
}

/// Proposed, never opposable, conclusion generated from a dossier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConclusionProposee {
    pub mention: String,
    pub opposable: bool,
    pub statut: StatutConclusion,
    pub juridiction: String,
    /// Applicable sources as `id (version, effet AAAA-MM-JJ)`.
    pub sources: Vec<String>,
    pub exigences_avec_constat: usize,
    pub exigences_a_revoir: usize,
}

impl ConclusionProposee {
    /// One-line wording shared by the HTML and PDF exports.
    #[must_use]
    pub fn resume(&self) -> String {
        match self.statut {
            StatutConclusion::NonEvalue => format!(
                "non_evalue : aucune source applicable chargée pour la juridiction {}.",
                self.juridiction
            ),
            StatutConclusion::Proposee => format!(
                "Relevé technique au regard de : {}. Exigences avec constat observé : {} ; à revoir : {}. Aucune conclusion de conformité ni présomption.",
                self.sources.join("; "),
                self.exigences_avec_constat,
                self.exigences_a_revoir
            ),
        }
    }
}

impl EaaProfile {
    /// Propose a conclusion for a dossier assessed on `assessed_at` (`AAAA-MM-JJ…`).
    ///
    /// A missing or unreadable outcome counts as to be reviewed; an unreadable
    /// date or a jurisdiction without a source in force gives `non_evalue`.
    #[must_use]
    pub fn conclusion_proposee(
        &self,
        juridiction: &str,
        assessed_at: &str,
        resultats: impl IntoIterator<Item = Option<EaaTechnicalOutcome>>,
    ) -> ConclusionProposee {
        let date = assessed_at
            .get(..10)
            .and_then(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok());
        let sources: Vec<String> = date.map_or_else(Vec::new, |date| {
            self.sources
                .iter()
                .filter(|source| source.applies_in(juridiction, date))
                .map(|source| {
                    format!(
                        "{} ({}, effet {})",
                        source.id,
                        source.version,
                        source.effective_from.as_deref().unwrap_or_default()
                    )
                })
                .collect()
        });
        let (mut constats, mut a_revoir) = (0, 0);
        for resultat in resultats {
            match resultat {
                Some(EaaTechnicalOutcome::FindingObserved) => constats += 1,
                Some(EaaTechnicalOutcome::NoFindingObserved) => {}
                Some(EaaTechnicalOutcome::RequiresReview) | None => a_revoir += 1,
            }
        }
        ConclusionProposee {
            mention: MENTION_NON_OPPOSABLE.to_owned(),
            opposable: false,
            statut: if sources.is_empty() {
                StatutConclusion::NonEvalue
            } else {
                StatutConclusion::Proposee
            },
            juridiction: juridiction.to_owned(),
            sources,
            exigences_avec_constat: constats,
            exigences_a_revoir: a_revoir,
        }
    }
}

/// Dossier state; also the kind of the journal event that led to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatDossier {
    Propose,
    Approuve,
    Rejete,
    Rouvert,
}

impl EtatDossier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Propose => "propose",
            Self::Approuve => "approuve",
            Self::Rejete => "rejete",
            Self::Rouvert => "rouvert",
        }
    }
}

/// Hashes of what a decision was taken on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empreinte {
    pub sources: String,
    pub mapping: String,
    /// Evidence hashes of the latest dossier of the same service.
    pub preuves: String,
}

/// One append-only journal entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvenementEaa {
    pub seq: i32,
    pub etat: EtatDossier,
    pub acteur: String,
    pub horodatage: DateTime<Utc>,
    pub dossier_hash: String,
    pub empreinte: Empreinte,
    pub motif: Option<String>,
}

impl EvenementEaa {
    /// The reopening event owed when `courante` differs from what this last
    /// event was taken on. It invalidates any approval.
    #[must_use]
    pub fn reouverture(
        &self,
        courante: &Empreinte,
        horodatage: DateTime<Utc>,
    ) -> Option<EvenementEaa> {
        let changements: Vec<&str> = [
            ("source", &self.empreinte.sources, &courante.sources),
            ("mapping", &self.empreinte.mapping, &courante.mapping),
            ("preuve", &self.empreinte.preuves, &courante.preuves),
        ]
        .into_iter()
        .filter_map(|(nom, avant, apres)| (avant != apres).then_some(nom))
        .collect();
        (!changements.is_empty()).then(|| EvenementEaa {
            seq: self.seq + 1,
            etat: EtatDossier::Rouvert,
            acteur: "systeme".to_owned(),
            horodatage,
            dossier_hash: self.dossier_hash.clone(),
            empreinte: courante.clone(),
            motif: Some(format!("changement : {}", changements.join(", "))),
        })
    }
}

/// Why a signatory decision is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RefusDecision {
    #[error("la décision doit être approuve ou rejete")]
    DecisionInvalide,
    #[error("un rejet exige un motif")]
    MotifManquant,
    #[error("le dossier a déjà reçu une décision")]
    DejaDecide,
    #[error("le hash ne correspond pas au dossier")]
    HashDifferent,
    #[error("aucune source applicable : rien à approuver")]
    SansSource,
    #[error("un dossier plus récent aux preuves différentes remplace celui-ci")]
    Remplace,
}

/// Check a signatory decision before it is journaled.
///
/// # Errors
///
/// Returns the first [`RefusDecision`] that applies.
pub fn verifier_decision(
    etat: EtatDossier,
    decision: EtatDossier,
    motif: Option<&str>,
    statut: StatutConclusion,
    remplace: bool,
) -> Result<(), RefusDecision> {
    if !matches!(decision, EtatDossier::Approuve | EtatDossier::Rejete) {
        return Err(RefusDecision::DecisionInvalide);
    }
    if matches!(etat, EtatDossier::Approuve | EtatDossier::Rejete) {
        return Err(RefusDecision::DejaDecide);
    }
    if decision == EtatDossier::Rejete {
        return if motif.is_some_and(|motif| !motif.trim().is_empty()) {
            Ok(())
        } else {
            Err(RefusDecision::MotifManquant)
        };
    }
    if statut == StatutConclusion::NonEvalue {
        return Err(RefusDecision::SansSource);
    }
    if remplace {
        return Err(RefusDecision::Remplace);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empreinte() -> Empreinte {
        Empreinte {
            sources: "s".into(),
            mapping: "m".into(),
            preuves: "p".into(),
        }
    }

    fn approuve() -> EvenementEaa {
        EvenementEaa {
            seq: 2,
            etat: EtatDossier::Approuve,
            acteur: "signataire".into(),
            horodatage: Utc::now(),
            dossier_hash: "h".into(),
            empreinte: empreinte(),
            motif: None,
        }
    }

    #[test]
    fn conclusion_is_never_opposable_and_non_evalue_without_an_applicable_source() {
        let profile = EaaProfile::embedded().expect("profile loads");
        let outcomes = [Some(EaaTechnicalOutcome::FindingObserved), None];

        let fr = profile.conclusion_proposee("FR", "2026-12-10T08:00:00Z", outcomes);
        assert_eq!(fr.statut, StatutConclusion::Proposee);
        assert!(!fr.opposable);
        assert_eq!(fr.mention, MENTION_NON_OPPOSABLE);
        assert_eq!((fr.exigences_avec_constat, fr.exigences_a_revoir), (1, 1));
        assert!(fr
            .sources
            .iter()
            .any(|s| s.starts_with("fr-decree-2023-931")));

        for (juridiction, date) in [("BE", "2026-12-10"), ("FR", "2020-01-01"), ("FR", "?")] {
            let conclusion = profile.conclusion_proposee(juridiction, date, outcomes);
            assert_eq!(conclusion.statut, StatutConclusion::NonEvalue);
            assert!(conclusion.sources.is_empty());
            assert!(conclusion.resume().starts_with("non_evalue"));
        }
    }

    #[test]
    fn every_requirement_maps_to_versioned_sources_and_criteria_or_controls() {
        let profile = EaaProfile::embedded().expect("profile loads");
        let crosswalk = profile.technical_crosswalk.as_ref().expect("crosswalk");
        for requirement in &profile.requirement {
            let id = requirement.id.to_string();
            let mapping = crosswalk
                .requirement
                .iter()
                .find(|row| row.id.to_string() == id)
                .unwrap_or_else(|| panic!("{id} is not mapped"));
            let source = profile
                .sources
                .iter()
                .find(|source| source.id == mapping.legal_source)
                .unwrap_or_else(|| panic!("{id} has no catalogued source"));
            assert!(!source.version.is_empty(), "{id} source version");
            assert!(!requirement.evidence_expected.is_empty(), "{id} evidence");
            assert!(
                !mapping.rgaa_links.is_empty() || !mapping.eaa_control_ids.is_empty(),
                "{id} has no criterion nor control"
            );
        }
    }

    #[test]
    fn a_change_of_source_mapping_or_evidence_reopens_and_names_it() {
        let dernier = approuve();
        assert_eq!(dernier.reouverture(&empreinte(), Utc::now()), None);
        for (champ, nom) in [(0, "source"), (1, "mapping"), (2, "preuve")] {
            let mut courante = empreinte();
            [
                &mut courante.sources,
                &mut courante.mapping,
                &mut courante.preuves,
            ][champ]
                .push('x');
            let event = dernier.reouverture(&courante, Utc::now()).expect(nom);
            assert_eq!((event.etat, event.seq), (EtatDossier::Rouvert, 3));
            assert_eq!(event.motif, Some(format!("changement : {nom}")));
        }
    }

    #[test]
    fn decisions_fail_closed() {
        use EtatDossier::{Approuve, Propose, Rejete, Rouvert};
        use StatutConclusion::{NonEvalue, Proposee};
        assert_eq!(
            verifier_decision(Propose, Approuve, None, Proposee, false),
            Ok(())
        );
        assert_eq!(
            verifier_decision(Rouvert, Approuve, None, Proposee, false),
            Ok(())
        );
        for (etat, decision, motif, statut, remplace, refus) in [
            (
                Propose,
                Rouvert,
                None,
                Proposee,
                false,
                RefusDecision::DecisionInvalide,
            ),
            (
                Propose,
                Rejete,
                Some(" "),
                Proposee,
                false,
                RefusDecision::MotifManquant,
            ),
            (
                Approuve,
                Approuve,
                None,
                Proposee,
                false,
                RefusDecision::DejaDecide,
            ),
            (
                Propose,
                Approuve,
                None,
                NonEvalue,
                false,
                RefusDecision::SansSource,
            ),
            (
                Rouvert,
                Approuve,
                None,
                Proposee,
                true,
                RefusDecision::Remplace,
            ),
        ] {
            assert_eq!(
                verifier_decision(etat, decision, motif, statut, remplace),
                Err(refus)
            );
        }
    }
}
