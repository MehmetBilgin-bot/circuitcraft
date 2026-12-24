//! Minimal JSON-Schema validator for the subset used by command I/O schemas:
//! `type`, `properties`, `required`, `additionalProperties` (`false` or a
//! schema for the other properties), `maxProperties`, `enum`, `minimum`,
//! `exclusiveMinimum`, `maximum`, `maxLength`, `items`, `minItems`, `maxItems`.

use serde_json::Value;

/// Validates `value` against `schema`; returns a path-qualified error.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "$", 0)
}

fn type_matches(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.as_f64().is_some_and(f64::is_finite),
        "integer" => v.is_i64() || v.is_u64(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => true,
    }
}

fn check(schema: &Value, v: &Value, path: &str, depth: usize) -> Result<(), String> {
    if depth > 32 {
        return Err(format!("{path}: nesting too deep"));
    }
    let types: Vec<&str> = match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !types.is_empty() && !types.iter().any(|t| type_matches(t, v)) {
        return Err(format!("{path}: expected {}", types.join(" or ")));
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array)
        && !options.contains(v)
    {
        return Err(format!(
            "{path}: must be one of {}",
            Value::Array(options.clone())
        ));
    }
    if let Some(n) = v.as_f64() {
        if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
            && n < min
        {
            return Err(format!("{path}: must be >= {min}"));
        }
        if let Some(min) = schema.get("exclusiveMinimum").and_then(Value::as_f64)
            && n <= min
        {
            return Err(format!("{path}: must be > {min}"));
        }
        if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
            && n > max
        {
            return Err(format!("{path}: must be <= {max}"));
        }
    }
    if let (Some(s), Some(min)) = (v.as_str(), schema.get("minLength").and_then(Value::as_u64))
        && (s.chars().count() as u64) < min
    {
        return Err(format!("{path}: needs at least {min} characters"));
    }
    if let (Some(s), Some(max)) = (v.as_str(), schema.get("maxLength").and_then(Value::as_u64))
        && s.chars().count() as u64 > max
    {
        return Err(format!("{path}: longer than {max} characters"));
    }
    if let Some(items) = v.as_array() {
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
            && items.len() as u64 > max
        {
            return Err(format!("{path}: more than {max} items"));
        }
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
            && (items.len() as u64) < min
        {
            return Err(format!("{path}: fewer than {min} items"));
        }
        if let Some(item_schema) = schema.get("items") {
            for (i, item) in items.iter().enumerate() {
                check(item_schema, item, &format!("{path}[{i}]"), depth + 1)?;
            }
        }
    }
    if let Some(obj) = v.as_object() {
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(req) = schema.get("required").and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(r) {
                    return Err(format!("{path}: missing required property {r:?}"));
                }
            }
        }
        if let Some(max) = schema.get("maxProperties").and_then(Value::as_u64)
            && obj.len() as u64 > max
        {
            return Err(format!("{path}: more than {max} properties"));
        }
        let extra = schema.get("additionalProperties");
        let closed = extra == Some(&Value::Bool(false));
        for (k, val) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(s) => check(s, val, &format!("{path}.{k}"), depth + 1)?,
                None if closed => return Err(format!("{path}: unknown property {k:?}")),
                None => {
                    if let Some(s) = extra.filter(|e| e.is_object()) {
                        check(s, val, &format!("{path}.{k}"), depth + 1)?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_subset() {
        let s = json!({"type":"object","required":["a"],"additionalProperties":false,
            "properties":{"a":{"type":"number","exclusiveMinimum":0},"b":{"type":"string","enum":["x","y"]}}});
        assert!(validate(&s, &json!({"a": 1.0})).is_ok());
        assert!(validate(&s, &json!({"a": 0})).is_err());
        assert!(validate(&s, &json!({})).is_err());
        assert!(validate(&s, &json!({"a": 1, "c": 2})).is_err());
        assert!(validate(&s, &json!({"a": 1, "b": "z"})).is_err());
        assert!(validate(&s, &json!([1])).is_err());
        let nullable = json!({"type": ["number", "null"]});
        assert!(validate(&nullable, &json!(null)).is_ok());
        assert!(validate(&nullable, &json!(1.5)).is_ok());
        assert!(validate(&nullable, &json!("x")).is_err());
        let open = json!({"type":"object","properties":{"a":{"type":"string"}},
            "additionalProperties":{"type":"number"},"maxProperties":2});
        assert!(validate(&open, &json!({"a": "x", "r": 1.0})).is_ok());
        assert!(validate(&open, &json!({"r": "x"})).is_err());
        assert!(validate(&open, &json!({"r": 1, "s": 2, "t": 3})).is_err());
    }
}
