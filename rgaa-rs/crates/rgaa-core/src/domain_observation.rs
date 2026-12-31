//! Stable fingerprints for domain-observation details.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Fingerprint a domain-observation detail independently of JSON object key order.
#[must_use]
pub fn detail_sha256(detail: &Value) -> String {
    let canonical = canonical_value(detail.clone());
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical).expect("JSON value is serializable"))
    )
}

/// SHA-256 of raw bytes, as lowercase hex (what `sha256sum` prints).
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn canonical_value(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<_> = object.into_iter().collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            let mut canonical = serde_json::Map::new();
            for (key, value) in entries {
                canonical.insert(key, canonical_value(value));
            }
            Value::Object(canonical)
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical_value).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::detail_sha256;
    use serde_json::json;

    #[test]
    fn detail_fingerprint_ignores_nested_object_key_order() {
        let captured = json!({"z": 1, "nested": {"b": 2, "a": 3}});
        let reloaded = serde_json::from_str(r#"{"nested":{"a":3,"b":2},"z":1}"#).unwrap();

        assert_eq!(detail_sha256(&captured), detail_sha256(&reloaded));
    }
}
