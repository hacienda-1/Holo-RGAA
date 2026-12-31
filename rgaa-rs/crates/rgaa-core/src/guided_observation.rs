//! Observation recueillie pendant un test guidé, au grain du test RGAA (#563).
//!
//! Une observation n'est pas une décision : elle dit ce qui a été collecté, par qui, quand,
//! dans quel environnement et avec quelle preuve (ou pourquoi il n'y en a pas). Elle ne
//! devient jamais un `Pass` ni un `Fail` par elle-même : [`TestObservation::to_outcome`]
//! la traduit toujours en `NeedsReview`, donc [`crate::reduce_test_outcomes`] garde le
//! critère ouvert tant qu'un [`crate::ReviewDecision`] humain ne l'a pas clos.
//!
//! Le résultat de [`TestObservation::to_outcome`] est une projection calculée à la lecture,
//! à ne pas stocker dans `CriterionResult::tests` : l'observation reste l'enregistrement,
//! et le test fermé par un relecteur est un autre `TestOutcome` (source `manual`) qui la
//! remplace dans le calcul.

use serde::{Deserialize, Serialize};

use crate::{CriterionStatus, EvidenceRef, TestOutcome};

/// D'où vient l'observation. La décision de revue est un autre acte
/// ([`crate::ReviewDecision`]) et n'a donc pas de variante ici.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSource {
    /// Mesure ou capture faite par le moteur via MCP.
    CollecteMcp,
    /// Navigation exploratoire de l'hôte (Claude for Chrome) : un indice, jamais une preuve.
    ExplorationChrome,
    /// Témoignage de la personne qui conduit le test.
    ObservationUtilisateur,
}

/// Réponse à la question d'observation. « Inconnu » et « besoin d'aide » sont des réponses
/// valides : le test guidé ne force jamais un verdict.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Unknown,
    NeedHelp,
}

/// Une observation, rattachée à un test exact.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TestObservation {
    /// Critère RGAA du test, par exemple `1.1` : une clé de test n'a de sens que dans lui.
    pub criterion_id: String,
    /// Clé du test dans son critère, comme [`TestOutcome::test_key`].
    pub test_key: String,
    pub source: ObservationSource,
    pub author: String,
    /// Horodatage RFC 3339.
    pub observed_at: String,
    /// Navigateur, OS et technologie d'assistance éventuelle.
    pub environment: String,
    pub answer: Answer,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<EvidenceRef>,
    /// Raison de l'absence de preuve, obligatoire quand `evidence` est vide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absence_reason: Option<String>,
}

/// Ce qui manque à une observation pour être enregistrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ObservationError {
    #[error("l'observation doit nommer le critère, le test, l'auteur, la date et l'environnement")]
    MissingField,
    #[error("sans preuve, l'observation doit dire pourquoi il n'y en a pas")]
    MissingEvidenceOrReason,
}

impl TestObservation {
    /// Refuse une observation qui ne dit pas de quel test, de qui, de quand, de quel
    /// environnement elle est, ou qui n'a ni preuve ni raison de son absence.
    pub fn validate(&self) -> Result<(), ObservationError> {
        let blank = |s: &str| s.trim().is_empty();
        if [
            &self.criterion_id,
            &self.test_key,
            &self.author,
            &self.observed_at,
            &self.environment,
        ]
        .into_iter()
        .any(|field| blank(field))
        {
            return Err(ObservationError::MissingField);
        }
        let reason = self.absence_reason.as_deref().is_some_and(|r| !blank(r));
        if self.evidence.is_empty() && !reason {
            return Err(ObservationError::MissingEvidenceOrReason);
        }
        Ok(())
    }

    /// Le test reste à revoir quelle que soit la réponse : ni témoignage, ni exploration,
    /// ni mesure ne ferme un test sans décision humaine séparée. Refuse une observation
    /// incomplète, pour qu'elle n'entre pas dans le calcul du critère.
    pub fn to_outcome(&self) -> Result<TestOutcome, ObservationError> {
        self.validate()?;
        let proofs: Vec<String> = self
            .evidence
            .iter()
            .map(|e| format!("{}:{}", e.kind, e.hash))
            .collect();
        let proofs = if proofs.is_empty() {
            format!(
                "sans preuve : {}",
                self.absence_reason.as_deref().unwrap_or_default().trim()
            )
        } else {
            format!("preuves : {}", proofs.join(", "))
        };
        Ok(TestOutcome {
            test_key: self.test_key.clone(),
            status: CriterionStatus::NeedsReview,
            source: format!("guided-observation:{}", self.source.label()),
            evidence: Some(format!(
                "{:?} — {} ({}, {}) ; {proofs}",
                self.answer, self.author, self.observed_at, self.environment
            )),
        })
    }
}

impl ObservationSource {
    fn label(self) -> &'static str {
        match self {
            Self::CollecteMcp => "collecte_mcp",
            Self::ExplorationChrome => "exploration_chrome",
            Self::ObservationUtilisateur => "observation_utilisateur",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reduce_test_outcomes;

    fn observation(answer: Answer) -> TestObservation {
        TestObservation {
            criterion_id: "1.1".into(),
            test_key: "1".into(),
            source: ObservationSource::ObservationUtilisateur,
            author: "Camille".into(),
            observed_at: "2026-12-31T10:00:00Z".into(),
            environment: "Firefox 140 / Windows 11 / NVDA 2026.3".into(),
            answer,
            evidence: vec![EvidenceRef::new("screenshot", "sha256:abc")],
            absence_reason: None,
        }
    }

    #[test]
    fn no_answer_closes_a_test() {
        let keys = vec!["1".to_owned()];
        for answer in [Answer::Yes, Answer::No, Answer::Unknown, Answer::NeedHelp] {
            for source in [
                ObservationSource::CollecteMcp,
                ObservationSource::ExplorationChrome,
                ObservationSource::ObservationUtilisateur,
            ] {
                let outcome = TestObservation {
                    source,
                    ..observation(answer)
                }
                .to_outcome()
                .expect("complete observation");
                assert_eq!(outcome.status, CriterionStatus::NeedsReview);
                assert_eq!(
                    reduce_test_outcomes(&[outcome], &keys),
                    Some(CriterionStatus::NeedsReview)
                );
            }
        }
    }

    #[test]
    fn a_guided_answer_does_not_close_a_test_another_mechanism_passed() {
        let mut passed = observation(Answer::Yes).to_outcome().unwrap();
        passed.status = CriterionStatus::Pass;
        passed.source = "axe-core".into();
        let both = [passed, observation(Answer::Yes).to_outcome().unwrap()];
        assert_eq!(
            reduce_test_outcomes(&both, &["1".to_owned()]),
            Some(CriterionStatus::NeedsReview)
        );
    }

    #[test]
    fn evidence_or_a_reason_is_required() {
        let mut o = observation(Answer::Unknown);
        assert_eq!(o.validate(), Ok(()));
        o.evidence.clear();
        assert_eq!(o.validate(), Err(ObservationError::MissingEvidenceOrReason));
        o.absence_reason = Some("  ".into());
        assert_eq!(o.validate(), Err(ObservationError::MissingEvidenceOrReason));
        o.absence_reason = Some("Capture impossible sur ce parcours".into());
        assert_eq!(o.validate(), Ok(()));
    }

    #[test]
    fn test_author_date_and_environment_are_required() {
        for blank in 0..5 {
            let mut o = observation(Answer::Yes);
            match blank {
                0 => o.test_key.clear(),
                4 => o.criterion_id.clear(),
                1 => o.author = " ".into(),
                2 => o.observed_at.clear(),
                _ => o.environment.clear(),
            }
            assert_eq!(o.validate(), Err(ObservationError::MissingField));
        }
    }

    #[test]
    fn the_source_is_kept_apart_in_the_outcome() {
        let mut o = observation(Answer::No);
        o.source = ObservationSource::ExplorationChrome;
        assert_eq!(
            o.to_outcome().unwrap().source,
            "guided-observation:exploration_chrome"
        );
    }

    #[test]
    fn observation_sources_have_distinct_stable_serde_values() -> serde_json::Result<()> {
        let sources = [
            (ObservationSource::CollecteMcp, "collecte_mcp"),
            (ObservationSource::ExplorationChrome, "exploration_chrome"),
            (
                ObservationSource::ObservationUtilisateur,
                "observation_utilisateur",
            ),
        ];

        for (source, expected) in sources {
            let json = serde_json::to_string(&source)?;
            assert_eq!(json, format!("\"{expected}\""));
            assert_eq!(serde_json::from_str::<ObservationSource>(&json)?, source);
        }
        Ok(())
    }

    #[test]
    fn an_old_test_outcome_without_evidence_stays_readable() -> serde_json::Result<()> {
        let json = r#"{"test_key":"1","status":"pass","source":"manual"}"#;
        let outcome: TestOutcome = serde_json::from_str(json)?;

        assert_eq!(outcome.test_key, "1");
        assert_eq!(outcome.status, CriterionStatus::Pass);
        assert_eq!(outcome.source, "manual");
        assert_eq!(outcome.evidence, None);
        Ok(())
    }

    #[test]
    fn an_incomplete_observation_has_no_outcome() {
        let mut o = observation(Answer::Yes);
        o.author.clear();
        assert_eq!(o.to_outcome(), Err(ObservationError::MissingField));
    }

    #[test]
    fn the_outcome_keeps_the_proof_references_or_the_absence_reason() {
        let with_proof = observation(Answer::Yes).to_outcome().unwrap();
        assert!(with_proof
            .evidence
            .unwrap()
            .contains("screenshot:sha256:abc"));
        let mut o = observation(Answer::Unknown);
        o.evidence.clear();
        o.absence_reason = Some("Capture impossible".into());
        assert!(o
            .to_outcome()
            .unwrap()
            .evidence
            .unwrap()
            .contains("Capture impossible"));
    }
}
