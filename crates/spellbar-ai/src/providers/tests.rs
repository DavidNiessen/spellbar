use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use serde_json::json;

use super::*;
use crate::ipc::{Message, Role};

/// What the fake server received: the head's lines and the body.
struct Received {
    head: Vec<String>,
    body: Value,
}

/// A server on this computer that answers one request with `status` and `body`.
fn serve(status: u16, content_type: &str, body: String) -> (String, mpsc::Receiver<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().expect("addr").port()
    );
    let (sender, receiver) = mpsc::channel();
    let content_type = content_type.to_owned();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut head = Vec::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("line");
            let line = line.trim_end().to_owned();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().expect("length");
            }
            head.push(line);
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).expect("body");
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        sender.send(Received { head, body: json }).expect("send");
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        )
        .expect("write");
    });
    (url, receiver)
}

fn provider(kind: ProviderKind, url: &str) -> Provider {
    Provider {
        id: "p".into(),
        name: "Test".into(),
        kind,
        base_url: url.into(),
        model: "test-model".into(),
    }
}

fn request() -> Request {
    Request::new(
        vec![
            Message::new(Role::System, "Be brief."),
            Message::new(Role::User, "Hi"),
        ],
        3,
    )
}

fn has_header(received: &Received, name: &str, value: &str) -> bool {
    received.head.iter().any(|line| {
        line.split_once(':')
            .is_some_and(|(key, found)| key.eq_ignore_ascii_case(name) && found.trim() == value)
    })
}

#[test]
fn an_openai_compatible_server_streams_an_answer() {
    let stream = [
        r#"{"choices":[{"delta":{"content":"Hello"}}]}"#,
        r#"{"choices":[{"delta":{"content":" there"},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":8,"completion_tokens":2}}"#,
        "[DONE]",
    ]
    .iter()
    .fold(String::new(), |mut all, data| {
        all.push_str("data: ");
        all.push_str(data);
        all.push_str("\n\n");
        all
    });
    let (url, received) = serve(200, "text/event-stream", stream);
    let mut text = String::new();
    let outcome = generate(
        &provider(ProviderKind::Ollama, &url),
        Some("secret"),
        &request(),
        &AtomicBool::new(false),
        &mut |token| text.push_str(&token),
    );
    assert_eq!(text, "Hello there");
    let Outcome::Finished { reason, usage, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(reason, FinishReason::Stop);
    assert_eq!(usage.completion_tokens, 2);
    let received = received.recv().expect("request");
    assert!(received.head[0].starts_with("POST /v1/chat/completions"));
    assert!(has_header(&received, "authorization", "Bearer secret"));
    assert_eq!(received.body["model"], "test-model");
    assert_eq!(received.body["max_tokens"], 4096);
}

#[test]
fn an_anthropic_compatible_server_streams_an_answer() {
    let stream = "event: message_start\n\
        data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\n\n\
        event: content_block_start\n\
        data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
        event: content_block_delta\n\
        data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi!\"}}\n\n\
        event: message_delta\n\
        data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":2}}\n\n\
        event: message_stop\n\
        data: {\"type\":\"message_stop\"}\n\n"
        .to_owned();
    let (url, received) = serve(200, "text/event-stream", stream);
    let base = url.trim_end_matches("/v1").to_owned();
    let mut text = String::new();
    let outcome = generate(
        &provider(ProviderKind::Anthropic, &base),
        Some("secret"),
        &request(),
        &AtomicBool::new(false),
        &mut |token| text.push_str(&token),
    );
    assert_eq!(text, "Hi!");
    assert!(matches!(
        outcome,
        Outcome::Finished {
            reason: FinishReason::Stop,
            ..
        }
    ));
    let received = received.recv().expect("request");
    assert!(received.head[0].starts_with("POST /v1/messages"));
    assert!(has_header(&received, "x-api-key", "secret"));
    assert!(has_header(
        &received,
        "anthropic-version",
        anthropic::VERSION
    ));
    assert_eq!(received.body["system"], "Be brief.");
}

#[test]
fn a_refused_key_says_what_to_check() {
    let (url, _received) = serve(
        401,
        "application/json",
        json!({"error": {"message": "Incorrect API key"}}).to_string(),
    );
    let outcome = generate(
        &provider(ProviderKind::LmStudio, &url),
        None,
        &request(),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    let Outcome::Failed { error } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(
        error.contains("401") && error.contains("Incorrect API key"),
        "{error}"
    );
    assert!(error.contains("API key in Settings"), "{error}");
}

#[test]
fn lists_models() {
    let (url, _received) = serve(
        200,
        "application/json",
        json!({"data": [{"id": "b"}, {"id": "a"}]}).to_string(),
    );
    let models = models(&provider(ProviderKind::Ollama, &url), None).expect("models");
    assert_eq!(models, ["a", "b"]);
}

#[test]
fn cancelling_ends_the_call_at_once() {
    // A server that accepts and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().expect("addr").port()
    );
    let calls = Calls::new();
    let (sender, receiver) = mpsc::channel();
    let call = calls
        .start(
            provider(ProviderKind::Ollama, &url),
            None,
            request(),
            Box::new(move |event| {
                let _ = sender.send(event);
            }),
        )
        .expect("start");
    assert!(Calls::owns(call));
    let _accepted = listener.accept().expect("accept");
    calls.cancel(call);
    let event = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("an end");
    assert!(matches!(
        event,
        StreamEvent::Done(Outcome::Finished {
            reason: FinishReason::Cancelled,
            ..
        })
    ));
}

#[test]
fn only_this_computer_is_local() {
    assert!(is_local("http://localhost:11434/v1"));
    assert!(is_local("http://127.0.0.1:1234"));
    assert!(is_local("http://[::1]:80/"));
    assert!(is_local("http://user@app.localhost/"));
    assert!(!is_local("https://api.openai.com/v1"));
    assert!(!is_local("http://192.168.1.5:11434"));
    assert!(!is_local("https://localhost.example.com"));
}

#[test]
fn a_remote_provider_needs_https() {
    let mut remote = provider(ProviderKind::Openai, "http://example.com/v1");
    assert!(remote.problem().expect("problem").contains("https"));
    remote.base_url = "https://example.com/v1".into();
    assert_eq!(remote.problem(), None);
    assert!(remote.leaves_device());
    assert!(!provider(ProviderKind::Ollama, "http://localhost:11434/v1").leaves_device());
}

#[test]
fn endpoints_follow_the_kind() {
    let anthropic = provider(ProviderKind::Anthropic, "https://api.anthropic.com/");
    assert_eq!(
        anthropic.endpoint(),
        "https://api.anthropic.com/v1/messages"
    );
    let proxied = provider(ProviderKind::Anthropic, "https://gateway.example/v1");
    assert_eq!(proxied.endpoint(), "https://gateway.example/v1/messages");
    let openai = provider(ProviderKind::Openai, "https://api.openai.com/v1");
    assert_eq!(
        openai.endpoint(),
        "https://api.openai.com/v1/chat/completions"
    );
}

#[test]
fn features_use_the_on_device_model_until_chosen() {
    let mut config = ProvidersConfig::default();
    assert_eq!(config.for_feature("chat"), None);
    assert!(config.choose("chat", Some("p")).is_err());
    config.save(provider(ProviderKind::Ollama, "http://localhost:11434/v1"));
    config.choose("chat", Some("p")).expect("choose");
    assert!(config.choose("everything", Some("p")).is_err());
    assert_eq!(config.for_feature("chat").map(|p| p.id.as_str()), Some("p"));
    assert_eq!(config.for_feature("translate"), None);
    assert_eq!(config.new_id("Test"), "test");
    assert_eq!(config.new_id("p"), "p-2");
    config.remove("p");
    assert_eq!(config.for_feature("chat"), None);
    assert!(config.features.is_empty());
}
