//! What the model is told of each MCP tool, for one profile: a pure function of the
//! tools as listed, so two opens give the same bytes.
//!
//! - Servers in name order, tools in listed order, after LOW's own tools.
//! - A tool is offered while the profile's tool count and token caps hold. Selection
//!   stops at the first tool that does not fit, so what is offered stays a prefix.
//! - The description is its first sentence, whitespace collapsed, at most 300 characters
//!   (Full) or 120 (Lean).
//! - The input schema keeps `type`, `properties`, `required`, `enum`, `items`, `anyOf`,
//!   `oneOf` and `additionalProperties: false`; property descriptions at most 80
//!   characters in Full and none in Lean. A local `$ref` is inlined to depth 6; a network
//!   `$ref` (never fetched) and deeper ones become `{}`. A root that is not an object
//!   rejects the tool, and so, over HTTP, does an `x-mcp-header` that breaks the rules.

use crate::tools::Profile;
use low_types::ToolSpec;
use serde_json::{Map, Value, json};

/// A tool's fate for one profile.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Offered(ToolSpec),
    /// Left out by a cap.
    Cap,
    /// Never offered, and why.
    Rejected(String),
}

/// One tool as listed, with what decides it.
pub struct Listed<'a> {
    pub raw: &'a Value,
    pub exposed: &'a str,
    /// Why it is never offered, whatever the profile (a filter, a bad `x-mcp-header`).
    pub rejected: Option<String>,
}

/// The caps of a profile.
#[derive(Clone, Copy, Debug)]
pub struct Caps {
    pub tools: u32,
    pub tokens: u32,
}

/// Each tool's verdict, in order, and the tokens the offered ones cost.
pub fn select(tools: &[Listed], profile: Profile, caps: Caps) -> (Vec<Verdict>, u32) {
    let mut out = Vec::with_capacity(tools.len());
    let (mut count, mut tokens, mut full) = (0u32, 0u32, false);
    for t in tools {
        if let Some(why) = &t.rejected {
            out.push(Verdict::Rejected(why.clone()));
            continue;
        }
        let spec = match trim(t.raw, t.exposed, profile) {
            Ok(s) => s,
            Err(why) => {
                out.push(Verdict::Rejected(why));
                continue;
            }
        };
        let cost = spec_tokens(&spec);
        if full || count + 1 > caps.tools || tokens + cost > caps.tokens {
            full = true;
            out.push(Verdict::Cap);
            continue;
        }
        count += 1;
        tokens += cost;
        out.push(Verdict::Offered(spec));
    }
    (out, tokens)
}

/// What a spec costs a prompt, estimated.
pub fn spec_tokens(spec: &ToolSpec) -> u32 {
    let text = serde_json::to_string(&json!({
        "name": spec.name, "description": spec.description, "input_schema": spec.input_schema
    }))
    .unwrap_or_default();
    low_providers::tokens::estimate(&text, low_providers::tokens::DEFAULT_BYTES_PER_TOKEN)
}

/// The spec of one tool for `profile`, or why it cannot be offered.
pub fn trim(raw: &Value, exposed: &str, profile: Profile) -> Result<ToolSpec, String> {
    let schema = raw
        .get("inputSchema")
        .ok_or_else(|| "it has no input schema".to_string())?;
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err("input schema is not an object".into());
    }
    let mut input_schema = node(schema, schema, profile, 0, true);
    if input_schema.get("properties").is_none() {
        input_schema["properties"] = json!({});
    }
    let name = raw.get("name").and_then(Value::as_str).unwrap_or_default();
    let words = raw
        .get("description")
        .and_then(Value::as_str)
        .filter(|d| !d.trim().is_empty())
        .or_else(|| raw.get("title").and_then(Value::as_str))
        .unwrap_or(name);
    let max = match profile {
        Profile::Full => 300,
        Profile::Lean => 120,
    };
    Ok(ToolSpec {
        name: exposed.to_string(),
        description: sentence(words, max),
        input_schema,
    })
}

/// The first sentence of `text`, whitespace collapsed, at most `max` characters (cut ones
/// end with `…`).
pub fn sentence(text: &str, max: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = collapsed.len();
    for (i, c) in collapsed.char_indices() {
        if matches!(c, '.' | '!' | '?') {
            let next = collapsed[i + c.len_utf8()..].chars().next();
            if next.is_none() || next == Some(' ') {
                end = i + c.len_utf8();
                break;
            }
        }
    }
    cut(&collapsed[..end], max)
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out = out.trim_end().to_string();
    out.push('…');
    out
}

/// Deepest local `$ref` inlined.
const MAX_REF_DEPTH: usize = 6;

fn node(v: &Value, root: &Value, profile: Profile, depth: usize, is_root: bool) -> Value {
    let Value::Object(o) = v else {
        return match v {
            Value::Bool(_) => v.clone(),
            _ => json!({}),
        };
    };
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        if depth >= MAX_REF_DEPTH {
            return json!({});
        }
        return match r.strip_prefix('#').and_then(|p| root.pointer(p)) {
            Some(target) if r.starts_with("#/") || r == "#" => {
                node(target, root, profile, depth + 1, false)
            }
            _ => json!({}),
        };
    }
    let mut out = Map::new();
    for (k, val) in o {
        match k.as_str() {
            "type" | "required" | "enum" => {
                out.insert(k.clone(), val.clone());
            }
            "properties" => {
                if let Value::Object(props) = val {
                    let props: Map<String, Value> = props
                        .iter()
                        .map(|(name, s)| (name.clone(), node(s, root, profile, depth, false)))
                        .collect();
                    out.insert(k.clone(), Value::Object(props));
                }
            }
            "items" => {
                out.insert(k.clone(), node(val, root, profile, depth, false));
            }
            "anyOf" | "oneOf" => {
                if let Value::Array(a) = val {
                    out.insert(
                        k.clone(),
                        Value::Array(
                            a.iter()
                                .map(|s| node(s, root, profile, depth, false))
                                .collect(),
                        ),
                    );
                }
            }
            "additionalProperties" if *val == Value::Bool(false) => {
                out.insert(k.clone(), val.clone());
            }
            "description" if !is_root && profile == Profile::Full => {
                if let Some(d) = val.as_str() {
                    let d = d.split_whitespace().collect::<Vec<_>>().join(" ");
                    out.insert(k.clone(), Value::String(cut(&d, 80)));
                }
            }
            _ => {}
        }
    }
    Value::Object(out)
}

/// What a server says of a tool (its `annotations`), as Settings shows them: never used
/// for a decision.
pub fn hints(raw: &Value) -> Vec<String> {
    let a = raw.get("annotations");
    [
        ("readOnlyHint", "read_only"),
        ("destructiveHint", "destructive"),
        ("idempotentHint", "idempotent"),
        ("openWorldHint", "open_world"),
    ]
    .iter()
    .filter(|(k, _)| a.and_then(|a| a.get(*k)).and_then(Value::as_bool) == Some(true))
    .map(|(_, h)| h.to_string())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, desc: &str) -> Value {
        json!({"name": name, "description": desc, "inputSchema": {
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object", "title": "T", "description": "root words",
            "properties": {
                "title": {"type": "string", "description": "The issue's title, shown in lists and on the issue page itself, which is long enough to cut", "examples": ["x"], "default": "y"},
                "labels": {"type": "array", "items": {"$ref": "#/$defs/label"}},
                "remote": {"$ref": "https://example.com/schema.json"},
                "mode": {"enum": ["a", "b"], "x-vendor": 1}
            },
            "required": ["title"],
            "additionalProperties": false,
            "$defs": {"label": {"type": "string", "description": "a label"}}
        }})
    }

    #[test]
    fn schemas_and_descriptions_are_trimmed_per_profile() {
        let raw = tool(
            "create_issue",
            "Open an issue.  It goes to\nthe tracker. More words.",
        );
        let full = trim(&raw, "mcp__t__create_issue", Profile::Full).unwrap();
        assert_eq!(full.name, "mcp__t__create_issue");
        assert_eq!(full.description, "Open an issue.");
        let s = &full.input_schema;
        assert_eq!(s["type"], "object");
        assert!(s.get("$schema").is_none() && s.get("title").is_none());
        assert!(s.get("description").is_none() && s.get("$defs").is_none());
        assert_eq!(s["additionalProperties"], false);
        assert_eq!(s["required"], json!(["title"]));
        let title = &s["properties"]["title"];
        assert!(title.get("examples").is_none() && title.get("default").is_none());
        let d = title["description"].as_str().unwrap();
        assert!(d.chars().count() <= 80 && d.ends_with('…'), "{d}");
        assert_eq!(
            s["properties"]["labels"]["items"],
            json!({"type":"string","description":"a label"})
        );
        assert_eq!(s["properties"]["remote"], json!({}));
        assert_eq!(s["properties"]["mode"], json!({"enum":["a","b"]}));

        let lean = trim(&raw, "mcp__t__create_issue", Profile::Lean).unwrap();
        assert!(
            lean.input_schema["properties"]["title"]
                .get("description")
                .is_none()
        );
        let long = "word ".repeat(100);
        assert_eq!(
            trim(&tool("x", &long), "x", Profile::Lean)
                .unwrap()
                .description
                .chars()
                .count(),
            120
        );
        assert_eq!(
            trim(&tool("x", &long), "x", Profile::Full)
                .unwrap()
                .description
                .chars()
                .count(),
            300
        );
        assert_eq!(sentence("v1.2 is out. Yes", 300), "v1.2 is out.");
    }

    #[test]
    fn a_root_that_is_not_an_object_is_rejected_and_refs_stop_at_depth_six() {
        let raw = json!({"name":"x","inputSchema":{"type":"string"}});
        assert_eq!(
            trim(&raw, "x", Profile::Full).unwrap_err(),
            "input schema is not an object"
        );
        let looped = json!({"name":"x","inputSchema":{"type":"object",
            "properties":{"n":{"$ref":"#/$defs/n"}},
            "$defs":{"n":{"type":"object","properties":{"next":{"$ref":"#/$defs/n"}}}}}});
        let spec = trim(&looped, "x", Profile::Full).unwrap();
        let mut at = &spec.input_schema["properties"]["n"];
        let mut depth = 0;
        while let Some(next) = at.get("properties").and_then(|p| p.get("next")) {
            at = next;
            depth += 1;
        }
        assert_eq!(depth, 6);
        assert_eq!(*at, json!({}));
    }

    #[test]
    fn caps_keep_a_stable_prefix_per_profile() {
        let raws: Vec<Value> = (0..6)
            .map(|i| tool(&format!("t{i}"), "Do a thing."))
            .collect();
        let names: Vec<String> = (0..6).map(|i| format!("mcp__s__t{i}")).collect();
        let mut listed: Vec<Listed> = raws
            .iter()
            .zip(&names)
            .map(|(raw, n)| Listed {
                raw,
                exposed: n,
                rejected: None,
            })
            .collect();
        listed[1].rejected = Some("excluded by `exclude`".into());
        let (v, tokens) = select(
            &listed,
            Profile::Lean,
            Caps {
                tools: 3,
                tokens: 10_000,
            },
        );
        let offered: Vec<usize> = v
            .iter()
            .enumerate()
            .filter(|(_, v)| matches!(v, Verdict::Offered(_)))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(offered, [0, 2, 3]);
        assert!(matches!(v[1], Verdict::Rejected(_)));
        assert_eq!(v[4], Verdict::Cap);
        assert!(tokens > 0);
        // A token cap that only the first fits.
        let one = match &v[0] {
            Verdict::Offered(s) => spec_tokens(s),
            _ => unreachable!(),
        };
        let (v, t) = select(
            &listed,
            Profile::Lean,
            Caps {
                tools: 40,
                tokens: one + 1,
            },
        );
        assert!(matches!(v[0], Verdict::Offered(_)));
        assert_eq!(v[2], Verdict::Cap);
        assert_eq!(v[5], Verdict::Cap);
        assert_eq!(t, one);
        // No tools for local models.
        let (v, _) = select(
            &listed,
            Profile::Lean,
            Caps {
                tools: 0,
                tokens: 1000,
            },
        );
        assert!(!v.iter().any(|v| matches!(v, Verdict::Offered(_))));
        // Byte-identical every time.
        let a = select(
            &listed,
            Profile::Full,
            Caps {
                tools: 40,
                tokens: 6000,
            },
        );
        let b = select(
            &listed,
            Profile::Full,
            Caps {
                tools: 40,
                tokens: 6000,
            },
        );
        assert_eq!(
            serde_json::to_string(&format!("{a:?}")).unwrap(),
            serde_json::to_string(&format!("{b:?}")).unwrap()
        );
    }

    #[test]
    fn hints_are_what_the_server_says() {
        let raw = json!({"annotations":{"readOnlyHint":true,"destructiveHint":false,"openWorldHint":true}});
        assert_eq!(hints(&raw), ["read_only", "open_world"]);
        assert!(hints(&json!({})).is_empty());
    }
}
