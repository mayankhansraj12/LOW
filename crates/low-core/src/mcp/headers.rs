//! The request headers Streamable HTTP mirrors from a request's body: `Mcp-Name`, and the
//! `Mcp-Param-<Name>` headers a tool's `x-mcp-header` annotations ask for, with the value
//! encoding of the spec (`=?base64?…?=` for what is not plain visible ASCII).

use base64::Engine;
use serde_json::Value;

/// A header value as the spec's "Value Encoding" says: as it is when it is plain visible
/// ASCII (with spaces and tabs inside), else Base64 of its UTF-8 between `=?base64?` and
/// `?=`. A plain value that looks like that sentinel is encoded too.
pub fn encode(value: &str) -> String {
    let plain = value
        .bytes()
        .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b));
    let edge = |c: char| c == ' ' || c == '\t';
    let edged = value.starts_with(edge) || value.ends_with(edge);
    let sentinel = value.starts_with("=?base64?") && value.ends_with("?=");
    if plain && !edged && !sentinel {
        value.to_string()
    } else {
        format!(
            "=?base64?{}?=",
            base64::engine::general_purpose::STANDARD.encode(value.as_bytes())
        )
    }
}

/// One `x-mcp-header` of a tool: the property path it reads and the header's name part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamHeader {
    pub path: Vec<String>,
    pub name: String,
}

/// `tchar` of RFC 9110 section 5.6.2.
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Keywords whose values are data, not schemas.
const DATA_KEYWORDS: &[&str] = &["enum", "const", "default", "examples", "example"];

/// The `x-mcp-header` annotations of an input schema, or why the tool must be rejected:
/// each must be a non-empty token, unique without regard to case, on a property of type
/// `string`, `integer` or `boolean` reached from the root through `properties` only.
pub fn param_headers(schema: &Value) -> Result<Vec<ParamHeader>, String> {
    let mut out = Vec::new();
    walk(schema, Some(Vec::new()), true, &mut out)?;
    let mut seen = std::collections::BTreeSet::new();
    for h in &out {
        if !seen.insert(h.name.to_ascii_lowercase()) {
            return Err(format!("x-mcp-header `{}` is used twice", h.name));
        }
    }
    Ok(out)
}

/// `path` is `Some` while the node is reached through `properties` only.
fn walk(
    node: &Value,
    path: Option<Vec<String>>,
    root: bool,
    out: &mut Vec<ParamHeader>,
) -> Result<(), String> {
    match node {
        Value::Object(o) => {
            if let Some(h) = o.get("x-mcp-header") {
                let name = h.as_str().unwrap_or_default();
                if name.is_empty() || !name.bytes().all(is_tchar) {
                    return Err(format!("x-mcp-header {h} is not a header name"));
                }
                let Some(path) = path.as_ref().filter(|_| !root) else {
                    return Err(format!(
                        "x-mcp-header `{name}` is not on a property reached through `properties` only"
                    ));
                };
                match o.get("type").and_then(Value::as_str) {
                    Some("string" | "integer" | "boolean") => {}
                    _ => {
                        return Err(format!(
                            "x-mcp-header `{name}` is on a property that is not a string, an integer or a boolean"
                        ));
                    }
                }
                out.push(ParamHeader {
                    path: path.clone(),
                    name: name.to_string(),
                });
            }
            for (k, v) in o {
                if k == "x-mcp-header" || DATA_KEYWORDS.contains(&k.as_str()) {
                    continue;
                }
                if k == "properties"
                    && let Value::Object(props) = v
                {
                    for (name, sub) in props {
                        let p = path.as_ref().map(|p| {
                            let mut p = p.clone();
                            p.push(name.clone());
                            p
                        });
                        walk(sub, p, false, out)?;
                    }
                } else {
                    walk(v, None, false, out)?;
                }
            }
            Ok(())
        }
        Value::Array(a) => {
            for v in a {
                walk(v, None, false, out)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The largest integer JavaScript holds exactly.
const SAFE: i64 = (1 << 53) - 1;

/// The `Mcp-Param-<Name>` headers of one call: each annotated property's value in
/// `arguments`, encoded. A value that is missing or `null` gives no header.
pub fn param_values(headers: &[ParamHeader], arguments: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for h in headers {
        let mut at = arguments;
        let mut found = true;
        for step in &h.path {
            match at.get(step) {
                Some(v) => at = v,
                None => {
                    found = false;
                    break;
                }
            }
        }
        if !found {
            continue;
        }
        let text = match at {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => match n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|f| f.fract() == 0.0 && f.abs() <= SAFE as f64)
                    .map(|f| f as i64)
            }) {
                Some(i) if (-SAFE..=SAFE).contains(&i) => i.to_string(),
                _ => continue,
            },
            _ => continue,
        };
        out.push((format!("Mcp-Param-{}", h.name), encode(&text)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_encode_as_the_spec_table_says() {
        for (value, want) in [
            ("us-west1", "us-west1"),
            ("Hello, 世界", "=?base64?SGVsbG8sIOS4lueVjA==?="),
            (" padded ", "=?base64?IHBhZGRlZCA=?="),
            ("line1\nline2", "=?base64?bGluZTEKbGluZTI=?="),
            ("=?base64?literal?=", "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="),
        ] {
            assert_eq!(encode(value), want, "{value:?}");
        }
        assert_eq!(encode("a b\tc"), "a b\tc");
    }

    #[test]
    fn annotations_are_found_through_properties_and_checked() {
        let schema = json!({"type":"object","properties":{
            "region":{"type":"string","x-mcp-header":"Region"},
            "query":{"type":"string"},
            "opts":{"type":"object","properties":{"dry":{"type":"boolean","x-mcp-header":"Dry-Run"}}},
            "n":{"type":"integer","x-mcp-header":"N","default":{"x-mcp-header":"ignored data"}}
        }});
        let hs = param_headers(&schema).unwrap();
        assert_eq!(hs.len(), 3);
        assert_eq!(hs[1].path, ["opts", "dry"]);
        let args = json!({"region":"us-west1","query":"SELECT 1","opts":{"dry":true},"n":42.0});
        let mut got = param_values(&hs, &args);
        got.sort();
        assert_eq!(
            got,
            [
                ("Mcp-Param-Dry-Run".to_string(), "true".to_string()),
                ("Mcp-Param-N".to_string(), "42".to_string()),
                ("Mcp-Param-Region".to_string(), "us-west1".to_string()),
            ]
        );
        assert!(param_values(&hs, &json!({"region": null})).is_empty());

        for (bad, why) in [
            (
                json!({"type":"object","properties":{"a":{"type":"number","x-mcp-header":"A"}}}),
                "not a string",
            ),
            (
                json!({"type":"object","properties":{"a":{"type":"string","x-mcp-header":""}}}),
                "not a header name",
            ),
            (
                json!({"type":"object","properties":{"a":{"type":"string","x-mcp-header":"A B"}}}),
                "not a header name",
            ),
            (
                json!({"type":"object","properties":{"a":{"type":"string","x-mcp-header":"X"},
                       "b":{"type":"string","x-mcp-header":"x"}}}),
                "used twice",
            ),
            (
                json!({"type":"object","properties":{"a":{"type":"array","items":
                       {"type":"string","x-mcp-header":"A"}}}}),
                "through `properties` only",
            ),
            (
                json!({"type":"object","properties":{"a":{"anyOf":[
                       {"type":"string","x-mcp-header":"A"}]}}}),
                "through `properties` only",
            ),
            (
                json!({"type":"object","x-mcp-header":"Root"}),
                "through `properties` only",
            ),
        ] {
            let e = param_headers(&bad).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }
}
