//! The client against the test server over stdio.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use spellbar_mcp::{Client, ConnectOptions, McpError, ServerConfig, Transport};

fn server(args: &[&str]) -> ServerConfig {
    ServerConfig {
        name: "test".into(),
        enabled: true,
        transport: Transport::Stdio {
            command: env!("CARGO_BIN_EXE_spellbar-mcp-test-server").into(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            env: BTreeMap::new(),
        },
    }
}

#[test]
fn lists_and_calls_tools() {
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = Arc::clone(&heard);
    let options = ConnectOptions {
        on_notification: Some(Arc::new(move |method: &str| {
            listener.lock().expect("unpoisoned").push(method.to_owned());
        })),
        ..ConnectOptions::default()
    };
    let client = Client::connect(&server(&[]), &options).expect("connected");
    assert_eq!(client.version(), "2025-11-25");
    assert_eq!(client.server_name(), "test-server");
    assert_eq!(client.instructions(), Some("Test tools."));
    client.ping().expect("pong");

    let tools = client.list_tools().expect("tools");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["echo", "fail", "slow", "change"], "both pages");
    assert!(tools[0].read_only);

    let never = || false;
    let echo = client
        .call_tool("echo", &json!({ "text": "hi" }), &never)
        .expect("echo");
    assert_eq!(echo.text, "hi");
    assert!(!echo.is_error);
    assert!(
        client
            .call_tool("fail", &json!({}), &never)
            .expect("answered")
            .is_error
    );
    let unknown = client.call_tool("nope", &json!({}), &never);
    assert!(matches!(unknown, Err(McpError::Rpc(error)) if error.code == -32602));

    // The server's own ping is answered, and its notification heard.
    assert_eq!(
        client
            .call_tool("change", &json!({}), &never)
            .expect("changed")
            .text,
        "changed"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while heard.lock().expect("unpoisoned").is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        *heard.lock().expect("unpoisoned"),
        ["notifications/tools/list_changed"]
    );
}

#[test]
fn a_call_can_be_cancelled() {
    let client = Client::connect(&server(&[]), &ConnectOptions::default()).expect("connected");
    let stop = AtomicBool::new(false);
    let started = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            stop.store(true, Ordering::Relaxed);
        });
        let answer = client.call_tool("slow", &json!({}), &|| stop.load(Ordering::Relaxed));
        assert_eq!(answer, Err(McpError::Cancelled));
    });
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn a_stateless_server_needs_no_handshake() {
    let client =
        Client::connect(&server(&["--stateless"]), &ConnectOptions::default()).expect("connected");
    assert_eq!(client.version(), "2026-07-28");
    assert_eq!(client.list_tools().expect("tools").len(), 4);
}

#[test]
fn a_crash_is_reported_with_the_last_error_line() {
    let client =
        Client::connect(&server(&["--crash"]), &ConnectOptions::default()).expect("connected");
    let error = client
        .call_tool("echo", &json!({ "text": "x" }), &|| false)
        .expect_err("crashed");
    let McpError::Transport(message) = error else {
        panic!("a transport error: {error:?}");
    };
    assert!(
        message.contains("stopped") || message.contains("closed"),
        "{message}"
    );
}

#[test]
fn a_missing_program_says_so() {
    let mut config = server(&[]);
    config.transport = Transport::Stdio {
        command: "/nonexistent/mcp-server".into(),
        args: Vec::new(),
        env: BTreeMap::new(),
    };
    let error = Client::connect(&config, &ConnectOptions::default()).expect_err("no program");
    assert!(error.to_string().contains("Could not start"), "{error}");
}
