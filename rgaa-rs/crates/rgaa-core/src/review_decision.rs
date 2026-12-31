//! Human review decisions on several kinds of target (PRD Holo Compte F-CTL-3).
//!
//! [`ReviewEvent`] is bound to an RGAA criterion, names its author as free text and
//! carries no evidence fingerprint. A [`ReviewDecision`] wraps one without changing
//! its shape, so every existing event stays readable ([`ReviewDecision::from_legacy`])
//! and no struct literal in the workspace has to change.
//!
//! This module only holds the data and the carry-forward rule. Nothing here lets an
//! agent produce a decision: signing belongs to the reviewer's key (R7, #573).

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::{CriterionStatus, ReviewEvent};

fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a decision is about.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewTarget {
    /// An RGAA criterion, or one test of it when `test_key` is set.
    RgaaTest {
        criterion_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_key: Option<String>,
    },
    /// A non-RGAA control of the catalogue. An SEO decision also names the page it is about.
    Control {
        control_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
    },
    /// A deliverable meant for a client account (brief, quote, e-mail, PR).
    Deliverable { deliverable_id: String },
    /// The page sample of one audit (#452): `urls` empty accepts the proposal,
    /// otherwise it is the auditor's replacement list.
    Echantillon {
        audit_id: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        urls: Vec<String>,
    },
}

/// Impact métier posé par le relecteur sur un contrôle (jamais une proposition du modèle).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BusinessImpact {
    Mineur,
    Majeur,
    Bloquant,
}

/// Les deux décisions de revue d'un résultat SEO.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Geste {
    /// Le point part au client.
    Retenir,
    /// Il n'y part pas.
    Ecarter,
}

/// Clé détenue uniquement par le relecteur authentifié.
#[derive(Clone, PartialEq, Eq)]
pub struct ReviewSigningKey(Vec<u8>);

impl ReviewSigningKey {
    /// Signe un message arbitraire avec la clé. La sortie tient sur une ligne,
    /// en hexadécimal : `sign_message(msg) == sign_message(msg)` toujours.
    #[must_use]
    pub fn sign_message(&self, message: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).expect("HMAC accepts any key length");
        mac.update(message);
        hex(mac.finalize().into_bytes())
    }

    /// Vérifie une signature produite par [`Self::sign_message`].
    #[must_use]
    pub fn verify_message(&self, message: &[u8], signature: &str) -> bool {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).expect("HMAC accepts any key length");
        mac.update(message);
        hex(mac.finalize().into_bytes())
            .as_bytes()
            .ct_eq(signature.as_bytes())
            .into()
    }

    pub fn new(secret: impl Into<Vec<u8>>) -> Self {
        Self(secret.into())
    }
}

impl std::fmt::Debug for ReviewSigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReviewSigningKey(..)")
    }
}

/// A reviewer's decision on one target, tied to the evidence it was taken on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewDecision {
    pub target: ReviewTarget,
    /// The reviewer's personal account (R5). `None` on a legacy event, whose `author` is free
    /// text and proves nothing about who reviewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Fingerprint of the evidence, or of the deliverable, that was reviewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_digest: Option<String>,
    /// Version of the control or of the reference the decision was taken against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_version: Option<String>,
    /// Signature made with the reviewer's key; absent on legacy events. Not verified by this
    /// type: until the verifier of #573 is wired, a present value proves nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// Impact métier, uniquement pour une cible contrôle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_impact: Option<BusinessImpact>,
    /// Retenir ou écarter; only on an SEO page decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geste: Option<Geste>,
    /// Set when the decision was carried to a later pass: the pass it was first taken on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_from: Option<String>,
    /// Set when this decision contests an earlier one: the signature of the contested
    /// decision, which stays in the journal untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contests: Option<String>,
    /// The decision itself; author and date are those of the original review.
    pub event: ReviewEvent,
}

impl ReviewDecision {
    /// Retenir ou écarter le résultat d'un contrôle SEO sur une page, à signer ensuite.
    /// `event.status` est le verdict relu (`Fail` pour « non conforme ») et `event.author` le
    /// compte personnel du relecteur. `None` si un « non conforme » est écarté sans motif.
    pub fn sur_page(
        control_id: String,
        page: String,
        geste: Geste,
        evidence_digest: String,
        control_version: String,
        event: ReviewEvent,
    ) -> Option<Self> {
        if geste == Geste::Ecarter
            && event.status == CriterionStatus::Fail
            && event.reason.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            target: ReviewTarget::Control {
                control_id,
                page: Some(page),
            },
            account: Some(event.author.clone()),
            evidence_digest: Some(evidence_digest),
            control_version: Some(control_version),
            signature: None,
            business_impact: None,
            geste: Some(geste),
            carried_from: None,
            contests: None,
            event,
        })
    }

    fn signing_payload(&self) -> Vec<u8> {
        let mut payload = serde_json::to_vec(&(
            &self.target,
            &self.account,
            &self.evidence_digest,
            &self.control_version,
            &self.business_impact,
            &self.event,
        ))
        .expect("review decision fields are serializable");
        // Appended only when set, so that older signatures stay valid.
        if let Some(geste) = self.geste {
            payload.extend(serde_json::to_vec(&geste).expect("a unit variant is serializable"));
        }
        if let Some(contests) = &self.contests {
            payload.extend(contests.as_bytes());
        }
        payload
    }

    /// Signs the complete decision with the reviewer's private key.
    pub fn sign(mut self, key: &ReviewSigningKey) -> Self {
        let mut mac = Hmac::<Sha256>::new_from_slice(&key.0).expect("HMAC accepts any key length");
        mac.update(b"rgaa-review-v1\0");
        mac.update(&self.signing_payload());
        self.signature = Some(hex(mac.finalize().into_bytes()));
        self
    }

    /// Verifies the signature before a decision is applied.
    pub fn verify_signature(&self, key: &ReviewSigningKey) -> bool {
        let Some(signature) = &self.signature else {
            return false;
        };
        let mut mac = Hmac::<Sha256>::new_from_slice(&key.0).expect("HMAC accepts any key length");
        mac.update(b"rgaa-review-v1\0");
        mac.update(&self.signing_payload());
        // `sign` stores the MAC hex-encoded: compare the same encoding.
        bool::from(
            hex(mac.finalize().into_bytes())
                .as_bytes()
                .ct_eq(signature.as_bytes()),
        )
    }

    /// Contests this decision: a new decision on the same target, evidence and version, by
    /// the author of `event`, pointing at this one. The contested decision is not modified and
    /// stays in the journal. `None` when this decision is unsigned (nothing to point at), or
    /// when `event` has no author or no reason. A page decision (one with a `geste`) is only
    /// contested with a replacement `geste`, else the contestation would have no effect; any
    /// other decision takes none. The result is unsigned: the reviewer signs it.
    pub fn contest(&self, event: ReviewEvent, geste: Option<Geste>) -> Option<Self> {
        if event.author.trim().is_empty()
            || event.reason.trim().is_empty()
            || self.geste.is_some() != geste.is_some()
        {
            return None;
        }
        Some(Self {
            target: self.target.clone(),
            account: Some(event.author.clone()),
            evidence_digest: self.evidence_digest.clone(),
            control_version: self.control_version.clone(),
            signature: None,
            business_impact: None,
            geste,
            carried_from: None,
            contests: Some(self.signature.clone()?),
            event,
        })
    }

    /// Reads an existing event as a decision on an RGAA criterion, with no
    /// fingerprint and no version: it can never be carried forward.
    pub fn from_legacy(criterion_id: &str, event: ReviewEvent) -> Self {
        Self {
            target: ReviewTarget::RgaaTest {
                criterion_id: criterion_id.to_string(),
                test_key: None,
            },
            account: None,
            evidence_digest: None,
            control_version: None,
            signature: None,
            business_impact: None,
            geste: None,
            carried_from: None,
            contests: None,
            event,
        }
    }

    /// V-4: the decision still holds on a later pass only when the evidence
    /// fingerprint and the control version are both known and unchanged. A
    /// deliverable approval is never carried (an approval is for one fingerprint
    /// and one send), and a legacy event has neither value, so it reopens.
    pub fn carry_forward(&self, evidence_digest: &str, control_version: &str) -> Option<Self> {
        if matches!(
            self.target,
            ReviewTarget::Deliverable { .. } | ReviewTarget::Echantillon { .. }
        ) {
            return None;
        }
        if self.evidence_digest.as_deref() != Some(evidence_digest)
            || self.control_version.as_deref() != Some(control_version)
        {
            return None;
        }
        let mut carried = self.clone();
        // Keep the first pass: carrying a carried decision must not hide its origin.
        if carried.carried_from.is_none() {
            carried.carried_from = Some(self.event.reviewed_at.clone());
        }
        Some(carried)
    }
}

/// Every decision on `target`, in journal order: a contested decision is listed before the
/// decision that contests it, and none is dropped.
pub fn decision_history<'a>(
    journal: &'a [ReviewDecision],
    target: &ReviewTarget,
) -> Vec<&'a ReviewDecision> {
    journal.iter().filter(|d| &d.target == target).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> ReviewEvent {
        ReviewEvent {
            status: CriterionStatus::Pass,
            author: "auditrice".to_string(),
            reviewed_at: "2026-10-07T10:00:00Z".to_string(),
            reason: "alternative présente".to_string(),
            evidence: Vec::new(),
            qualification: None,
        }
    }

    fn decision(target: ReviewTarget) -> ReviewDecision {
        ReviewDecision {
            target,
            account: Some("relectrice@agence.test".to_string()),
            evidence_digest: Some("sha256:aa".to_string()),
            control_version: Some("v1".to_string()),
            signature: None,
            business_impact: None,
            geste: None,
            carried_from: None,
            contests: None,
            event: event(),
        }
    }

    fn control() -> ReviewTarget {
        ReviewTarget::Control {
            control_id: "ctl-1".to_string(),
            page: None,
        }
    }

    #[test]
    fn unchanged_evidence_and_version_carry_with_original_author_and_date() {
        let carried = decision(control())
            .carry_forward("sha256:aa", "v1")
            .expect("carried");
        assert_eq!(carried.event.author, "auditrice");
        assert_eq!(
            carried.carried_from.as_deref(),
            Some("2026-10-07T10:00:00Z")
        );
        // Carrying again keeps the first pass.
        let again = carried.carry_forward("sha256:aa", "v1").expect("carried");
        assert_eq!(again.carried_from.as_deref(), Some("2026-10-07T10:00:00Z"));
    }

    #[test]
    fn one_changed_byte_or_a_new_version_reopens_the_review() {
        let d = decision(control());
        assert!(d.carry_forward("sha256:ab", "v1").is_none());
        assert!(d.carry_forward("sha256:aa", "v2").is_none());
    }

    #[test]
    fn a_deliverable_approval_is_never_carried() {
        let d = decision(ReviewTarget::Deliverable {
            deliverable_id: "brief-1".to_string(),
        });
        assert!(d.carry_forward("sha256:aa", "v1").is_none());
    }

    #[test]
    fn a_legacy_event_stays_readable_and_reopens() -> serde_json::Result<()> {
        let json = r#"{"status":"fail","author":"auditrice","reviewed_at":"2026-10-07T10:00:00Z","reason":"alternative absente"}"#;
        let legacy: ReviewEvent = serde_json::from_str(json)?;
        let d = ReviewDecision::from_legacy("1.1", legacy.clone());
        assert_eq!(d.event, legacy);
        assert!(matches!(d.target, ReviewTarget::RgaaTest { .. }));
        assert!(d.carry_forward("sha256:aa", "v1").is_none());
        // A free-text author is not a verified account.
        assert_eq!(d.account, None);
        let back: ReviewDecision = serde_json::from_str(&serde_json::to_string(&d)?)?;
        assert_eq!(back, d);
        Ok(())
    }

    #[test]
    fn signature_requires_the_reviewer_key_and_detects_tampering() {
        let key = ReviewSigningKey::new(b"reviewer-secret".to_vec());
        let signed = decision(control()).sign(&key);
        assert!(signed.verify_signature(&key));
        assert!(!signed.verify_signature(&ReviewSigningKey::new(b"other".to_vec())));
        let mut changed = signed.clone();
        changed.event.reason.push('x');
        assert!(!changed.verify_signature(&key));
    }

    fn sur_page(page: &str, geste: Geste, status: CriterionStatus) -> Option<ReviewDecision> {
        let event = ReviewEvent {
            status,
            reason: String::new(),
            ..event()
        };
        ReviewDecision::sur_page(
            "T01".to_string(),
            page.to_string(),
            geste,
            "sha256:aa".to_string(),
            "1".to_string(),
            event,
        )
    }

    #[test]
    fn only_discarding_a_non_conforming_result_requires_a_reason() {
        use CriterionStatus::{Fail, NeedsReview};
        assert!(sur_page("/a", Geste::Ecarter, Fail).is_none());
        assert!(sur_page("/a", Geste::Ecarter, NeedsReview).is_some());
        assert!(sur_page("/a", Geste::Retenir, Fail).is_some());
    }

    #[test]
    fn a_page_decision_signs_its_page_and_gesture_and_carries_them() {
        let key = ReviewSigningKey::new(b"reviewer-secret".to_vec());
        let signed = sur_page("/a", Geste::Retenir, CriterionStatus::Fail)
            .expect("decision")
            .sign(&key);
        let carried = signed.carry_forward("sha256:aa", "1").expect("carried");
        assert!(carried.verify_signature(&key));
        assert_eq!(carried.target, signed.target);
        assert_eq!(carried.geste, Some(Geste::Retenir));

        let mut other_gesture = signed.clone();
        other_gesture.geste = Some(Geste::Ecarter);
        assert!(!other_gesture.verify_signature(&key));
        let mut other_page = signed.clone();
        other_page.target = ReviewTarget::Control {
            control_id: "T01".to_string(),
            page: Some("/b".to_string()),
        };
        assert!(!other_page.verify_signature(&key));
    }

    #[test]
    fn a_decision_stored_before_page_and_gesture_still_verifies() -> serde_json::Result<()> {
        let json = r#"{"target":{"kind":"control","control_id":"ctl-1"},"account":"relectrice@agence.test","evidence_digest":"sha256:aa","control_version":"v1","signature":"05a5b6810f43e3c0cd54b5e4eb50c146a1c38a0bd7fe4a6121d8cb72d7a23ee2","event":{"status":"pass","author":"auditrice","reviewed_at":"2026-10-07T10:00:00Z","reason":"alternative présente"}}"#;
        let stored: ReviewDecision = serde_json::from_str(json)?;
        assert_eq!(stored.target, control());
        assert_eq!(stored.geste, None);
        assert!(stored.verify_signature(&ReviewSigningKey::new(b"reviewer-secret".to_vec())));
        Ok(())
    }

    #[test]
    fn a_contestation_keeps_both_decisions_with_author_date_and_reason() {
        let key = ReviewSigningKey::new(b"reviewer-secret".to_vec());
        let first = decision(control()).sign(&key);
        let new_event = ReviewEvent {
            status: CriterionStatus::Fail,
            author: "second@agence.test".to_string(),
            reviewed_at: "2026-10-08T09:00:00Z".to_string(),
            reason: "l'alternative est absente en mobile".to_string(),
            ..event()
        };
        let contesting = first
            .contest(new_event, None)
            .expect("contested")
            .sign(&key);
        assert_eq!(contesting.contests, first.signature);
        assert!(contesting.verify_signature(&key));
        // Pointing at another decision changes the signature.
        let mut redirected = contesting.clone();
        redirected.contests = Some("autre".to_string());
        assert!(!redirected.verify_signature(&key));

        let journal = vec![first.clone(), contesting.clone()];
        let history = decision_history(&journal, &control());
        assert_eq!(history, vec![&first, &contesting]);
        assert_eq!(history[0].event.status, CriterionStatus::Pass);
        assert_eq!(history[0].event.author, "auditrice");
        assert_eq!(history[1].event.author, "second@agence.test");
        assert_eq!(history[1].event.reviewed_at, "2026-10-08T09:00:00Z");
        assert!(decision_history(
            &journal,
            &ReviewTarget::Deliverable {
                deliverable_id: "x".to_string()
            }
        )
        .is_empty());
    }

    #[test]
    fn a_contestation_needs_a_signed_decision_an_author_and_a_reason() {
        let key = ReviewSigningKey::new(b"reviewer-secret".to_vec());
        let signed = decision(control()).sign(&key);
        let blank = |reason: &str, author: &str| ReviewEvent {
            reason: reason.to_string(),
            author: author.to_string(),
            ..event()
        };
        assert!(signed.contest(blank("  ", "a@agence.test"), None).is_none());
        assert!(signed.contest(blank("motif", " "), None).is_none());
        assert!(decision(control())
            .contest(blank("motif", "a@agence.test"), None)
            .is_none());
        assert!(signed
            .contest(blank("motif", "a@agence.test"), None)
            .is_some());
    }

    #[test]
    fn a_decision_stored_before_contestation_still_reads_and_verifies() -> serde_json::Result<()> {
        // Same record as `a_decision_stored_before_page_and_gesture_still_verifies`.
        let json = r#"{"target":{"kind":"control","control_id":"ctl-1"},"account":"relectrice@agence.test","evidence_digest":"sha256:aa","control_version":"v1","signature":"05a5b6810f43e3c0cd54b5e4eb50c146a1c38a0bd7fe4a6121d8cb72d7a23ee2","event":{"status":"pass","author":"auditrice","reviewed_at":"2026-10-07T10:00:00Z","reason":"alternative présente"}}"#;
        let stored: ReviewDecision = serde_json::from_str(json)?;
        assert_eq!(stored.contests, None);
        assert!(stored.verify_signature(&ReviewSigningKey::new(b"reviewer-secret".to_vec())));
        assert!(!serde_json::to_string(&stored)?.contains("contests"));
        Ok(())
    }

    #[test]
    fn contesting_a_page_decision_replaces_its_gesture() {
        let key = ReviewSigningKey::new(b"reviewer-secret".to_vec());
        let page = sur_page("/a", Geste::Retenir, CriterionStatus::Fail)
            .expect("decision")
            .sign(&key);
        let event = ReviewEvent {
            reason: "faux positif".to_string(),
            ..event()
        };
        assert!(page.contest(event.clone(), None).is_none());
        let contesting = page
            .contest(event.clone(), Some(Geste::Ecarter))
            .expect("contested")
            .sign(&key);
        assert_eq!(contesting.geste, Some(Geste::Ecarter));
        assert!(contesting.verify_signature(&key));
        // A decision with no gesture takes none.
        assert!(decision(control())
            .sign(&key)
            .contest(event, Some(Geste::Ecarter))
            .is_none());
    }
}
