use serde::{Deserialize, Serialize};

/// Who produced a piece of evidence.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceProvenance {
    /// Attached by a reviewer.
    Human,
    /// Captured by the pipeline (DOM snapshot, screenshot, probe).
    Machine,
}

/// Criteria whose probe is partial and whose remainder is a human judgement:
/// a machine snapshot alone never closes them (#799, owner decision of 2027-01-01).
pub const HUMAN_EVIDENCE_CRITERIA: &[&str] = &[
    "1.6", "4.13", "8.7", "10.9", "11.3", "11.8", "11.11", "12.8", "13.10", "13.12",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceRef {
    pub kind: String,
    pub hash: String,
    pub location: Option<String>,
    /// Absent on audits persisted before the field existed: read as machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<EvidenceProvenance>,
}

impl EvidenceRef {
    pub fn new(kind: impl Into<String>, hash: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            hash: hash.into(),
            location: None,
            provenance: None,
        }
    }

    /// Evidence attached by a reviewer.
    pub fn human(kind: impl Into<String>, hash: impl Into<String>) -> Self {
        Self {
            provenance: Some(EvidenceProvenance::Human),
            ..Self::new(kind, hash)
        }
    }

    /// Only an explicit `human` provenance counts; a missing one reads as machine.
    pub fn is_human(&self) -> bool {
        self.provenance == Some(EvidenceProvenance::Human)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_reference_preserves_kind_and_hash() {
        let evidence = EvidenceRef::new("dom_snapshot", "sha256:abc");
        let json = serde_json::to_string(&evidence).unwrap();
        let decoded: EvidenceRef = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, evidence);
    }

    #[test]
    fn provenance_is_optional_and_a_missing_one_reads_as_machine() {
        let legacy: EvidenceRef =
            serde_json::from_str(r#"{"kind":"dom_snapshot","hash":"sha256:abc","location":null}"#)
                .unwrap();
        assert!(!legacy.is_human());
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("provenance"));

        let human = EvidenceRef::human("screenshot", "sha256:def");
        let json = serde_json::to_string(&human).unwrap();
        assert!(json.contains(r#""provenance":"human""#));
        assert!(serde_json::from_str::<EvidenceRef>(&json)
            .unwrap()
            .is_human());
    }
}
