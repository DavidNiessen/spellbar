//! JSON-RPC 2.0 messages as MCP uses them.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The method does not exist.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// The parameters are wrong.
pub const INVALID_PARAMS: i64 = -32602;
/// The message is not a valid request.
pub const INVALID_REQUEST: i64 = -32600;
/// The message is not JSON.
pub const PARSE_ERROR: i64 = -32700;
/// Something failed in the server.
pub const INTERNAL_ERROR: i64 = -32603;

/// An error object of a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    /// The error code.
    pub code: i64,
    /// What went wrong.
    pub message: String,
    /// More about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// An error with `code` and `message`.
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// Any message: a request (`id` and `method`), a notification (`method` alone) or a response
/// (`id` with `result` or `error`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Message {
    /// The request's or response's ID.
    #[serde(default)]
    pub id: Option<Value>,
    /// The method of a request or notification.
    #[serde(default)]
    pub method: Option<String>,
    /// Its parameters.
    #[serde(default)]
    pub params: Option<Value>,
    /// A response's result.
    #[serde(default)]
    pub result: Option<Value>,
    /// A response's error.
    #[serde(default)]
    pub error: Option<RpcError>,
}

impl Message {
    /// Whether this is a response (to one of our requests).
    pub fn is_response(&self) -> bool {
        self.method.is_none() && self.id.is_some()
    }

    /// The numeric ID, for responses to our requests.
    pub fn number(&self) -> Option<u64> {
        self.id.as_ref().and_then(Value::as_u64)
    }
}

/// A request.
pub fn request(id: u64, method: &str, params: Option<Value>) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    message
}

/// A notification.
pub fn notification(method: &str, params: Option<Value>) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    message
}

/// A response with `result`.
pub fn result(id: Value, result: Value) -> Value {
    let mut message = json!({ "jsonrpc": "2.0" });
    message["id"] = id;
    message["result"] = result;
    message
}

/// A response with `error`.
pub fn error(id: Value, error: &RpcError) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "error": error });
    message["id"] = id;
    message
}
