//! Stable fingerprints for domain-observation details.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Fingerprint a domain-observation detail independently of JSON object key order.
#[must_use]
pub fn detail_sha256(detail: &Value) -> String {
    let canonical = canonical_value(detail);
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical).expect("JSON value is serializable"))
    )
}

fn canonical_value(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<_> = object.keys().collect();
            keys.sort_unstable();
            let mut canonical = serde_json::Map::new();
            for key in keys {
                canonical.insert(key.clone(), canonical_value(&object[key]));
            }
            Value::Object(canonical)
        }
        Value::Array(values) => Value::Array(values.iter().map(canonical_value).collect()),
        _ => value.clone(),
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
