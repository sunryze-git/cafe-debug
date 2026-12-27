//! Checks a tool's arguments against its input schema, so that the schema is the only list of rules
use serde_json::Value;

/// Supports the keywords the tools use. `name` says where the value is, in the error.
pub fn check(schema: &Value, value: &Value, name: &str) -> Result<(), String> {
    let kind = schema["type"].as_str().unwrap_or_default();
    let matches = match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        _ => unreachable!("a tool's schema has the type `{kind}`"),
    };
    if !matches {
        let article = if matches!(kind, "object" | "array" | "integer") {
            "an"
        } else {
            "a"
        };
        return Err(format!("{name} must be {article} {kind}"));
    }

    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        let names: Vec<_> = allowed.iter().filter_map(Value::as_str).collect();
        return Err(format!("{name} must be one of {}", names.join(", ")));
    }

    if let Some(number) = value.as_f64() {
        check_number(schema, number, name)?;
    }
    if let Some(text) = value.as_str() {
        check_size(schema, "Length", text.len(), name, "characters")?;
    }
    if let Some(items) = value.as_array() {
        check_size(schema, "Items", items.len(), name, "items")?;
        for (index, item) in items.iter().enumerate() {
            check(&schema["items"], item, &format!("{name}[{index}]"))?;
        }
    }
    if let Some(object) = value.as_object() {
        let properties = schema["properties"].as_object().expect("an object schema");
        for (key, value) in object {
            let Some(property) = properties.get(key) else {
                // serde_json keeps the keys sorted only without its preserve_order feature
                let mut known: Vec<_> = properties.keys().map(String::as_str).collect();
                known.sort_unstable();
                return Err(if known.is_empty() {
                    format!("{name} takes no arguments, so not `{key}`")
                } else {
                    format!("{name} has no `{key}`; it takes {}", known.join(", "))
                });
            };
            check(property, value, key)?;
        }
        let required = schema["required"].as_array().into_iter().flatten();
        if let Some(missing) = required
            .filter_map(Value::as_str)
            .find(|key| !object.contains_key(*key))
        {
            return Err(format!("{name} needs `{missing}`"));
        }
    }
    Ok(())
}

fn check_number(schema: &Value, number: f64, name: &str) -> Result<(), String> {
    let minimum = schema["minimum"].as_f64();
    let maximum = schema["maximum"].as_f64();
    if minimum.is_none_or(|minimum| number >= minimum)
        && maximum.is_none_or(|maximum| number <= maximum)
    {
        return Ok(());
    }
    Err(match (minimum, maximum) {
        (Some(minimum), Some(maximum)) => format!("{name} must be from {minimum} to {maximum}"),
        (Some(minimum), None) => format!("{name} must be at least {minimum}"),
        (None, Some(maximum)) => format!("{name} must be at most {maximum}"),
        (None, None) => unreachable!(),
    })
}

fn check_size(
    schema: &Value,
    keyword: &str,
    size: usize,
    name: &str,
    unit: &str,
) -> Result<(), String> {
    let limit = |prefix: &str| schema[format!("{prefix}{keyword}")].as_u64();
    if limit("min").is_some_and(|minimum| (size as u64) < minimum) {
        return Err(format!("{name} has too few {unit}"));
    }
    if limit("max").is_some_and(|maximum| size as u64 > maximum) {
        return Err(format!("{name} has too many {unit}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn errors_name_the_argument_and_the_rule() {
        let schema = json!({"type": "object", "required": ["screen"], "properties": {
            "screen": {"type": "string", "enum": ["tv", "gamepad"]},
            "path": {"type": "string", "minLength": 1, "maxLength": 3},
            "x": {"type": "integer", "minimum": 0, "maximum": 853},
            "steps": {"type": "array", "minItems": 1, "items": {
                "type": "object", "properties": {"ms": {"type": "number", "minimum": 20}}}}
        }});
        for (arguments, message) in [
            (json!({}), "tool needs `screen`"),
            (json!([]), "tool must be an object"),
            (
                json!({"screen": "phone"}),
                "screen must be one of tv, gamepad",
            ),
            (json!({"screen": 1}), "screen must be a string"),
            (json!({"screen": "tv", "x": 854}), "x must be from 0 to 853"),
            (json!({"screen": "tv", "x": -1}), "x must be from 0 to 853"),
            (json!({"screen": "tv", "x": 1.5}), "x must be an integer"),
            (
                json!({"screen": "tv", "path": ""}),
                "path has too few characters",
            ),
            (
                json!({"screen": "tv", "path": "abcd"}),
                "path has too many characters",
            ),
            (
                json!({"screen": "tv", "steps": []}),
                "steps has too few items",
            ),
            (
                json!({"screen": "tv", "steps": [{"ms": 1}]}),
                "ms must be at least 20",
            ),
            (
                json!({"screen": "tv", "steps": [3]}),
                "steps[0] must be an object",
            ),
            (
                json!({"screen": "tv", "y": 1}),
                "tool has no `y`; it takes path, screen, steps, x",
            ),
        ] {
            assert_eq!(check(&schema, &arguments, "tool").unwrap_err(), message);
        }
        let valid = json!({"screen": "tv", "x": 853, "path": "abc", "steps": [{"ms": 20}, {}]});
        assert_eq!(check(&schema, &valid, "tool"), Ok(()));
    }
}
