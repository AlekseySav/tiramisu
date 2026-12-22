use anyhow::{anyhow, Result};
use serde_json::Value;

/// Check whether every object field in `subset` matches the corresponding field in `value`.
/// Nested objects match recursively. Arrays and scalar values require exact equality.
pub fn is_subset(subset: &Value, value: &Value) -> bool {
    match (subset, value) {
        (Value::Object(pattern), Value::Object(value)) => pattern.iter().all(|(key, expected)| {
            value
                .get(key)
                .is_some_and(|actual| is_subset(expected, actual))
        }),
        _ => subset == value,
    }
}

/// Replace each one-field `{ "from": "/path" }` object in a template with the
/// value at that JSON Pointer in the context. Return an error for an invalid
/// reference or a missing value.
pub fn resolve_references(template: &Value, context: &Value) -> Result<Value> {
    match template {
        Value::Object(fields) if fields.len() == 1 && fields.contains_key("from") => {
            let path = fields["from"]
                .as_str()
                .ok_or_else(|| anyhow!("reference must be a JSON Pointer string"))?;
            context
                .pointer(path)
                .cloned()
                .ok_or_else(|| anyhow!("pointer `{path}` did not match a value"))
        }
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| Ok((key.clone(), resolve_references(value, context)?)))
            .collect::<Result<_>>()
            .map(Value::Object),
        Value::Array(values) => values
            .iter()
            .map(|value| resolve_references(value, context))
            .collect::<Result<_>>()
            .map(Value::Array),
        value => Ok(value.clone()),
    }
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_nested_object_fields_and_requires_exact_arrays() {
        let event = json!({"type": "control", "source": "prompt", "value": {
            "type": "updated", "text": "work", "items": ["a", "b"]
        }});
        assert!(is_subset(
            &json!({"value": {"type": "updated", "items": ["a", "b"]}}),
            &event
        ));
        assert!(!is_subset(&json!({"value": {"items": ["a"]}}), &event));
        assert!(!is_subset(&json!({"value": {"missing": null}}), &event));
    }

    #[test]
    fn resolves_array_indices_and_escaped_keys() {
        let context = json!({"a/b": [{"~name": "work"}]});
        assert_eq!(
            resolve_references(&json!({"from": "/a~1b/0/~0name"}), &context).unwrap(),
            "work"
        );
        assert!(resolve_references(&json!({"from": "/a~1b/1"}), &context).is_err());
    }
}
