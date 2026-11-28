//! JSON-RPC 2.0 messages as MCP uses them: integer request ids (unique among those in
//! flight), the protocol's error codes, and the `_meta` a modern request carries.

use serde_json::{Map, Value, json};

/// The modern protocol revision LOW speaks.
pub const MODERN: &str = "2026-07-28";
/// The legacy revision LOW asks for in `initialize`.
pub const LEGACY: &str = "2025-11-25";
/// Legacy revisions LOW accepts from a server's `initialize` answer, on any transport.
pub const LEGACY_ACCEPTED: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
/// The one more legacy revision LOW accepts over stdio (its HTTP was HTTP+SSE).
pub const LEGACY_STDIO_ONLY: &str = "2024-11-05";

/// `HeaderMismatch`: the HTTP headers do not match the body.
pub const HEADER_MISMATCH: i64 = -32020;
/// `MissingRequiredClientCapability`.
pub const MISSING_CAPABILITY: i64 = -32021;
/// `UnsupportedProtocolVersion`, with `data.supported`.
pub const UNSUPPORTED_VERSION: i64 = -32022;
pub const METHOD_NOT_FOUND: i64 = -32601;

/// The error codes that only a modern server returns.
pub fn is_modern_code(code: i64) -> bool {
    matches!(
        code,
        HEADER_MISMATCH | MISSING_CAPABILITY | UNSUPPORTED_VERSION
    )
}

/// Whether LOW speaks the legacy revision `v` over this transport.
pub fn legacy_accepted(v: &str, stdio: bool) -> bool {
    LEGACY_ACCEPTED.contains(&v) || (stdio && v == LEGACY_STDIO_ONLY)
}

/// A JSON-RPC error object.
#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn from_value(v: &Value) -> Option<RpcError> {
        let code = v.get("code")?.as_i64()?;
        Some(RpcError {
            code,
            message: v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            data: v.get("data").cloned(),
        })
    }

    /// The versions a `-32022` lists in `data.supported`.
    pub fn supported(&self) -> Vec<String> {
        self.data
            .as_ref()
            .and_then(|d| d.get("supported"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MCP error {}: {}", self.code, self.message)
    }
}

/// One message from a server.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// The answer to request `id`.
    Response {
        id: u64,
        result: Result<Value, RpcError>,
    },
    /// A response whose id is not one of LOW's (a string, or an error with no id).
    Stray(Option<RpcError>),
    Notification {
        method: String,
        params: Value,
    },
    /// A request from the server (legacy servers only: `ping`, sampling, ...).
    Request {
        id: Value,
        method: String,
        params: Value,
    },
}

/// Read one message. `None` when it is not a JSON-RPC message.
pub fn parse(v: Value) -> Option<Incoming> {
    let Value::Object(mut o) = v else {
        return None;
    };
    let method = o.get("method").and_then(Value::as_str).map(str::to_string);
    let params = o.remove("params").unwrap_or(Value::Null);
    match (method, o.get("id").cloned()) {
        (Some(method), Some(id)) if !id.is_null() => Some(Incoming::Request { id, method, params }),
        (Some(method), _) => Some(Incoming::Notification { method, params }),
        (None, id) => {
            let error = o.get("error").and_then(RpcError::from_value);
            let result = o.remove("result");
            if result.is_none() && error.is_none() {
                return None;
            }
            match id.as_ref().and_then(Value::as_u64) {
                Some(id) => Some(Incoming::Response {
                    id,
                    result: match error {
                        Some(e) => Err(e),
                        None => Ok(result.unwrap_or(Value::Null)),
                    },
                }),
                None => Some(Incoming::Stray(error)),
            }
        }
    }
}

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn notification(method: &str, params: Option<Value>) -> Value {
    match params {
        Some(p) => json!({"jsonrpc": "2.0", "method": method, "params": p}),
        None => json!({"jsonrpc": "2.0", "method": method}),
    }
}

pub fn response(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

pub fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// `{"name":"low","version":"<this version>"}`: all LOW tells a server of itself.
pub fn client_info() -> Value {
    json!({"name": "low", "version": env!("CARGO_PKG_VERSION")})
}

/// The `_meta` of a modern request for `version`.
pub fn meta(version: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientInfo": client_info(),
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

/// `params` with the modern `_meta` added.
pub fn with_meta(params: Value, version: &str) -> Value {
    let mut o = match params {
        Value::Object(o) => o,
        _ => Map::new(),
    };
    o.insert("_meta".into(), meta(version));
    Value::Object(o)
}

/// The `initialize` request's params.
pub fn initialize_params() -> Value {
    json!({"protocolVersion": LEGACY, "capabilities": {}, "clientInfo": client_info()})
}

/// What a result's `resultType` says: absent is `complete`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultType {
    Complete,
    InputRequired,
    Unknown,
}

pub fn result_type(result: &Value) -> ResultType {
    match result.get("resultType").and_then(Value::as_str) {
        None | Some("complete") => ResultType::Complete,
        Some("input_required") => ResultType::InputRequired,
        Some(_) => ResultType::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_told_apart() {
        assert_eq!(
            parse(json!({"jsonrpc":"2.0","id":3,"result":{"a":1}})),
            Some(Incoming::Response {
                id: 3,
                result: Ok(json!({"a":1}))
            })
        );
        let Some(Incoming::Response { result: Err(e), .. }) = parse(json!({"jsonrpc":"2.0",
            "id":1,"error":{"code":-32022,"message":"Unsupported protocol version",
            "data":{"supported":["2025-11-25"],"requested":"2026-07-28"}}}))
        else {
            panic!("an error response")
        };
        assert_eq!(e.code, UNSUPPORTED_VERSION);
        assert_eq!(e.supported(), ["2025-11-25"]);
        assert!(matches!(
            parse(json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})),
            Some(Incoming::Notification { .. })
        ));
        assert!(matches!(
            parse(json!({"jsonrpc":"2.0","id":"s1","method":"ping"})),
            Some(Incoming::Request { .. })
        ));
        assert!(matches!(
            parse(json!({"jsonrpc":"2.0","id":"x","result":{}})),
            Some(Incoming::Stray(None))
        ));
        assert_eq!(parse(json!([1, 2])), None);
        assert_eq!(parse(json!({"hello": 1})), None);
    }

    #[test]
    fn modern_requests_carry_meta_and_name_only_low() {
        let p = with_meta(json!({"cursor": "c"}), MODERN);
        assert_eq!(p["cursor"], "c");
        assert_eq!(
            p["_meta"]["io.modelcontextprotocol/protocolVersion"],
            MODERN
        );
        assert_eq!(
            p["_meta"]["io.modelcontextprotocol/clientCapabilities"],
            json!({})
        );
        let info = &p["_meta"]["io.modelcontextprotocol/clientInfo"];
        assert_eq!(info.as_object().unwrap().len(), 2);
        assert_eq!(info["name"], "low");
        assert_eq!(result_type(&json!({})), ResultType::Complete);
        assert_eq!(
            result_type(&json!({"resultType":"input_required"})),
            ResultType::InputRequired
        );
        assert_eq!(result_type(&json!({"resultType":"x"})), ResultType::Unknown);
        assert!(legacy_accepted("2024-11-05", true) && !legacy_accepted("2024-11-05", false));
        assert!(!legacy_accepted("2026-07-28", true));
    }
}
