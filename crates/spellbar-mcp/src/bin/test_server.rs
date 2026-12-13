//! A small MCP server over stdio for the client's tests (not shipped with the app).
//!
//! Tools: `echo` (answers its `text`), `fail` (a tool failure), `slow` (answers after five
//! seconds) and `change` (announces that the tool list changed). `--stateless` answers
//! `initialize` as unknown, like the stateless revision; `--crash` exits on the first call.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn send(out: &mut impl Write, message: &Value) {
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let stateless = args.iter().any(|arg| arg == "--stateless");
    let crash = args.iter().any(|arg| arg == "--crash");
    eprintln!("test server started");
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default();
        let params = &message["params"];
        let reply = match method {
            "initialize" if stateless => json!({ "jsonrpc": "2.0", "id": id, "error": {
                "code": -32601, "message": "Method not found" } }),
            "initialize" => json!({ "jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": params["protocolVersion"],
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": { "name": "test-server", "version": "1.0.0" },
                "instructions": "Test tools."
            } }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => {
                let page = params["cursor"].as_str() == Some("2");
                let tools = if page {
                    json!([{ "name": "slow", "description": "Takes its time",
                             "inputSchema": { "type": "object" } },
                           { "name": "change", "description": "Changes the tools",
                             "inputSchema": { "type": "object" } }])
                } else {
                    json!([{ "name": "echo", "title": "Echo", "description": "Answers its text",
                             "inputSchema": { "type": "object",
                                 "properties": { "text": { "type": "string" } },
                                 "required": ["text"] },
                             "annotations": { "readOnlyHint": true } },
                           { "name": "fail", "description": "Always fails",
                             "inputSchema": { "type": "object" } }])
                };
                let mut result = json!({ "tools": tools });
                if !page {
                    result["nextCursor"] = json!("2");
                }
                json!({ "jsonrpc": "2.0", "id": id, "result": result })
            }
            "tools/call" => {
                if crash {
                    eprintln!("crashing as asked");
                    std::process::exit(3);
                }
                let arguments = &params["arguments"];
                match params["name"].as_str().unwrap_or_default() {
                    "echo" => json!({ "jsonrpc": "2.0", "id": id, "result": {
                        "content": [{ "type": "text", "text": arguments["text"] }] } }),
                    "fail" => json!({ "jsonrpc": "2.0", "id": id, "result": {
                        "content": [{ "type": "text", "text": "it broke" }], "isError": true } }),
                    "slow" => {
                        std::thread::sleep(std::time::Duration::from_secs(5));
                        json!({ "jsonrpc": "2.0", "id": id, "result": {
                            "content": [{ "type": "text", "text": "done" }] } })
                    }
                    "change" => {
                        // A request of the server's own first, which the client must answer.
                        send(
                            &mut out,
                            &json!({ "jsonrpc": "2.0", "id": "s1", "method": "ping" }),
                        );
                        send(
                            &mut out,
                            &json!({ "jsonrpc": "2.0",
                            "method": "notifications/tools/list_changed" }),
                        );
                        json!({ "jsonrpc": "2.0", "id": id, "result": {
                            "content": [{ "type": "text", "text": "changed" }] } })
                    }
                    other => json!({ "jsonrpc": "2.0", "id": id, "error": {
                        "code": -32602, "message": format!("Unknown tool: {other}") } }),
                }
            }
            _ => json!({ "jsonrpc": "2.0", "id": id, "error": {
                "code": -32601, "message": "Method not found" } }),
        };
        send(&mut out, &reply);
    }
}
