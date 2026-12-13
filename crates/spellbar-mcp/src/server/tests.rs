use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::Mutex;

use super::*;
use crate::client::{Client, ConnectOptions, McpError};
use crate::config::{ServerConfig, Transport};

#[derive(Default)]
struct Fake {
    approved: Mutex<Vec<String>>,
    seen: Mutex<Vec<String>>,
}

impl ServerHandler for Fake {
    fn tools(&self) -> Vec<LocalTool> {
        vec![LocalTool {
            name: "current_time".into(),
            title: "Current Time".into(),
            description: "The time".into(),
            input_schema: json!({ "type": "object" }),
        }]
    }

    fn admit(&self, client: &str) -> Admission {
        let mut seen = self.seen.lock().expect("unpoisoned");
        if !seen.iter().any(|name| name == client) {
            seen.push(client.to_owned());
        }
        if self
            .approved
            .lock()
            .expect("unpoisoned")
            .iter()
            .any(|name| name == client)
        {
            Admission::Allowed
        } else {
            Admission::Waiting
        }
    }

    fn call(&self, client: &str, name: &str, _arguments: &Value) -> Result<String, String> {
        Ok(format!("{name} for {client}: 12:00"))
    }
}

fn config(url: String, token: &str) -> ServerConfig {
    ServerConfig {
        name: "spellbar".into(),
        enabled: true,
        transport: Transport::Http {
            url,
            headers: BTreeMap::from([("Authorization".to_owned(), format!("Bearer {token}"))]),
        },
    }
}

#[test]
fn approved_clients_call_tools_over_http() {
    let fake = Arc::new(Fake::default());
    let server = Server::start(0, "secret".into(), fake.clone()).expect("started");
    let options = ConnectOptions {
        client_name: "agent".into(),
        ..ConnectOptions::default()
    };
    let client = Client::connect(&config(server.url(), "secret"), &options).expect("connected");
    assert_eq!(client.version(), PROTOCOL_VERSION);
    assert_eq!(client.server_name(), "spellbar");
    assert_eq!(*fake.seen.lock().expect("unpoisoned"), ["agent"]);
    // Not approved yet.
    let waiting = client.list_tools().expect_err("waiting");
    assert!(
        matches!(&waiting, McpError::Rpc(error) if error.code == NOT_APPROVED),
        "{waiting}"
    );

    fake.approved
        .lock()
        .expect("unpoisoned")
        .push("agent".into());
    let tools = client.list_tools().expect("tools");
    assert_eq!(tools[0].name, "current_time");
    let answer = client
        .call_tool("current_time", &json!({}), &|| false)
        .expect("called");
    assert_eq!(answer.text, "current_time for agent: 12:00");
    assert!(client.call_tool("nope", &json!({}), &|| false).is_err());
}

#[test]
fn a_wrong_token_is_refused() {
    let server = Server::start(0, "secret".into(), Arc::new(Fake::default())).expect("started");
    let error = Client::connect(&config(server.url(), "guess"), &ConnectOptions::default())
        .expect_err("refused");
    assert!(error.to_string().contains("401"), "{error}");
}

fn raw(server: &Server, request: &str) -> String {
    let mut stream = TcpStream::connect(server.address()).expect("connected");
    stream.write_all(request.as_bytes()).expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("answer");
    answer
}

#[test]
fn web_pages_and_other_hosts_are_refused() {
    let server = Server::start(0, "secret".into(), Arc::new(Fake::default())).expect("started");
    let port = server.address().port();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let request = |extra: &str, host: &str| {
        format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer secret\r\n{extra}\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let local = format!("127.0.0.1:{port}");
    assert!(raw(&server, &request("", &local)).starts_with("HTTP/1.1 200"));
    assert!(
        raw(
            &server,
            &request("Origin: https://evil.example\r\n", &local)
        )
        .starts_with("HTTP/1.1 403")
    );
    assert!(
        raw(&server, &request("", &format!("evil.example:{port}"))).starts_with("HTTP/1.1 421")
    );
    assert!(
        raw(
            &server,
            &format!("GET /mcp HTTP/1.1\r\nHost: {local}\r\nAuthorization: Bearer secret\r\n\r\n")
        )
        .starts_with("HTTP/1.1 405")
    );
}
