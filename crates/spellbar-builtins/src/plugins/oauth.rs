//! Signing in for plugins (`OAuthClient` in `@spellbar/api`): the OAuth 2.0 authorization code
//! flow with PKCE (RFC 7636) and a loopback redirect (RFC 8252 §7.3), carried out by the app.
//!
//! The app opens the provider's sign-in page in the browser with a redirect to
//! `http://127.0.0.1:<port>/oauth/callback`, waits there for the answer, checks its `state`,
//! trades the code for tokens and keeps them in the OS keychain under the plugin and provider,
//! so the plugin never sees the code verifier and a second plugin never sees the tokens.
//! Only providers the manifest lists under `capabilities.oauth` can be used, and their
//! sign-in and token URLs must be on that host or below it.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use spellbar_plugin::PluginId;

use super::preferences::SecretStore;
use super::{HttpRequest, HttpResponse};

/// How long the user has to sign in.
pub(super) const SIGN_IN_TIMEOUT: Duration = Duration::from_mins(5);

/// The path the provider redirects to.
const CALLBACK_PATH: &str = "/oauth/callback";

/// Tokens refresh this long before they expire.
const EXPIRY_MARGIN: u64 = 60;

/// What a plugin asks to sign in to.
#[allow(
    clippy::struct_field_names,
    reason = "`client_id` is the protocol's name for it"
)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Client {
    /// The provider's host, as the manifest lists it: `github.com`.
    pub provider: String,
    /// The sign-in page.
    pub authorize_url: String,
    /// Where codes and refresh tokens become tokens.
    pub token_url: String,
    /// The plugin's client ID at the provider.
    pub client_id: String,
    /// Scopes, separated by spaces.
    #[serde(default)]
    pub scope: Option<String>,
    /// More parameters for the sign-in page, such as `prompt` or `audience`.
    #[serde(default)]
    pub params: Map<String, Value>,
}

/// Tokens of one sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// The client the tokens belong to.
    pub client_id: String,
}

impl Tokens {
    /// Whether the access token has expired, or soon will.
    pub fn expired(&self, now: u64) -> bool {
        self.expires_at
            .is_some_and(|expires| now + EXPIRY_MARGIN >= expires)
    }
}

/// Seconds since the Unix epoch.
pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// What the app does for the flow: open the browser and send the token request.
pub(super) trait Agent {
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

/// Where a plugin's tokens for `provider` are kept.
fn secret_name(plugin: &PluginId, provider: &str) -> String {
    format!("{plugin}/oauth/{provider}")
}

/// The sign-ins of every plugin.
pub(super) struct OAuth {
    pub secrets: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for OAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth").finish_non_exhaustive()
    }
}

/// The host of an `https:` URL (or `http:` to this computer, for development).
fn https_host(url: &str) -> Option<String> {
    let (host, _) = super::api::url_host(url)?;
    let secure = url.to_ascii_lowercase().starts_with("https://");
    (secure || matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")).then_some(host)
}

/// Checks that `client`'s URLs belong to its provider.
pub(super) fn validate(client: &Client) -> Result<(), String> {
    let provider = client.provider.to_ascii_lowercase();
    for (name, url) in [
        ("authorizeUrl", &client.authorize_url),
        ("tokenUrl", &client.token_url),
    ] {
        let host = https_host(url).ok_or_else(|| format!("{name} must be an https URL"))?;
        if host != provider && !host.ends_with(&format!(".{provider}")) {
            return Err(format!(
                "{name} must be on {provider}, the provider the plugin signs in to"
            ));
        }
    }
    if client.client_id.trim().is_empty() || client.client_id.len() > 512 {
        return Err("clientId must be given".into());
    }
    if client
        .scope
        .as_ref()
        .is_some_and(|scope| scope.len() > 2048)
    {
        return Err("scope is too long".into());
    }
    for (key, value) in &client.params {
        if !value.is_string() {
            return Err(format!("params.{key} must be a string"));
        }
        if matches!(
            key.as_str(),
            "response_type"
                | "client_id"
                | "redirect_uri"
                | "state"
                | "code_challenge"
                | "code_challenge_method"
                | "scope"
        ) {
            return Err(format!("params.{key} is set by Spellbar"));
        }
    }
    Ok(())
}

/// `text` for a URL query or form: unreserved characters stay, the rest is percent-encoded.
pub(super) fn form_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Undoes [`form_encode`] (and `+` for spaces).
fn form_decode(text: &str) -> String {
    fn hex(byte: u8) -> Option<u8> {
        char::from(byte)
            .to_digit(16)
            .and_then(|digit| u8::try_from(digit).ok())
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| Some(hex(*bytes.get(index + 1)?)? * 16 + hex(*bytes.get(index + 2)?)?))
            .flatten();
        match (bytes[index], escaped) {
            (_, Some(byte)) => {
                out.push(byte);
                index += 3;
            }
            (b'+', None) => {
                out.push(b' ');
                index += 1;
            }
            (byte, None) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The pairs of a query or form body.
fn form_pairs(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (form_decode(key), form_decode(value))
        })
        .collect()
}

/// `length` random characters a URL can carry as they are.
fn random_text(length: usize) -> Result<String, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut bytes = vec![0u8; length];
    getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
    Ok(bytes
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]))
        .collect())
}

/// The S256 code challenge of `verifier`.
pub(super) fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The sign-in page's URL.
fn authorize_link(client: &Client, redirect: &str, state: &str, challenge: &str) -> String {
    let mut pairs = vec![
        ("response_type".to_owned(), "code".to_owned()),
        ("client_id".to_owned(), client.client_id.clone()),
        ("redirect_uri".to_owned(), redirect.to_owned()),
        ("state".to_owned(), state.to_owned()),
        ("code_challenge".to_owned(), challenge.to_owned()),
        ("code_challenge_method".to_owned(), "S256".to_owned()),
    ];
    if let Some(scope) = client.scope.as_ref().filter(|scope| !scope.is_empty()) {
        pairs.push(("scope".to_owned(), scope.clone()));
    }
    for (key, value) in &client.params {
        if let Some(value) = value.as_str() {
            pairs.push((key.clone(), value.to_owned()));
        }
    }
    let query: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect();
    let separator = if client.authorize_url.contains('?') {
        '&'
    } else {
        '?'
    };
    format!("{}{separator}{}", client.authorize_url, query.join("&"))
}

/// What the browser brought back to the loopback address.
#[derive(Debug, PartialEq, Eq)]
enum Callback {
    Code { code: String, state: String },
    Refused(String),
}

const PAGE_DONE: &str = "<!doctype html><meta charset=utf-8><title>Spellbar</title>\
<body style=\"font:15px system-ui;margin:4em;text-align:center\">\
<h1 style=\"font-size:20px\">You are signed in</h1><p>You can close this tab and go back to Spellbar.</p>";

const PAGE_REFUSED: &str = "<!doctype html><meta charset=utf-8><title>Spellbar</title>\
<body style=\"font:15px system-ui;margin:4em;text-align:center\">\
<h1 style=\"font-size:20px\">Not signed in</h1><p>You can close this tab and go back to Spellbar.</p>";

/// Reads one request from the browser and answers it; `None` for requests that are not the
/// callback, such as the favicon.
fn answer_browser(stream: &TcpStream) -> Option<Callback> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    // The headers are not needed, but are read so the browser sees a complete exchange.
    let mut header = String::new();
    while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
        header.clear();
    }
    let target = line.split_whitespace().nth(1)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut writer = stream;
    if path != CALLBACK_PATH {
        let _ = writer
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let pairs = form_pairs(query);
    let get = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let callback = match (get("code"), get("state"), get("error")) {
        (_, _, Some(error)) => Callback::Refused(match get("error_description") {
            Some(description) => format!("{error}: {description}"),
            None => error,
        }),
        (Some(code), Some(state), None) => Callback::Code { code, state },
        _ => Callback::Refused("the provider sent no code".into()),
    };
    let page = match callback {
        Callback::Code { .. } => PAGE_DONE,
        Callback::Refused(_) => PAGE_REFUSED,
    };
    let _ = write!(
        writer,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    Some(callback)
}

/// Waits on `listener` for the callback until `deadline`.
fn wait_for_callback(listener: &TcpListener, deadline: Instant) -> Result<Callback, String> {
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                if let Some(callback) = answer_browser(&stream) {
                    return Ok(callback);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("signing in took too long".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("the sign-in callback failed: {error}")),
        }
    }
}

/// The tokens in a token endpoint's answer: JSON, or a form for providers that answer so.
fn read_tokens(
    response: &HttpResponse,
    client_id: &str,
    earlier: Option<&Tokens>,
) -> Result<Tokens, String> {
    let text = String::from_utf8_lossy(&response.body);
    let fields: Map<String, Value> = serde_json::from_str::<Map<String, Value>>(&text)
        .unwrap_or_else(|_| {
            form_pairs(text.trim())
                .into_iter()
                .map(|(key, value)| (key, Value::String(value)))
                .collect()
        });
    let field = |name: &str| fields.get(name).and_then(Value::as_str).map(str::to_owned);
    if let Some(error) = field("error") {
        return Err(match field("error_description") {
            Some(description) => format!("the provider refused: {error}: {description}"),
            None => format!("the provider refused: {error}"),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "the provider answered with status {}",
            response.status
        ));
    }
    let access_token = field("access_token").ok_or("the provider sent no access token")?;
    let expires_in = fields.get("expires_in").and_then(|value| {
        value
            .as_u64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    });
    Ok(Tokens {
        access_token,
        // A refresh answer may leave the refresh token out: the old one stays good.
        refresh_token: field("refresh_token")
            .or_else(|| earlier.and_then(|tokens| tokens.refresh_token.clone())),
        expires_at: expires_in.map(|seconds| now() + seconds),
        scope: field("scope").or_else(|| earlier.and_then(|tokens| tokens.scope.clone())),
        token_type: field("token_type"),
        id_token: field("id_token"),
        client_id: client_id.to_owned(),
    })
}

fn token_request(url: &str, form: &[(&str, &str)]) -> HttpRequest {
    let body = form
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    HttpRequest {
        url: url.to_owned(),
        method: "POST".into(),
        headers: vec![
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
            ("Accept".into(), "application/json".into()),
        ],
        body: Some(body.into_bytes()),
    }
}

impl OAuth {
    /// The stored tokens of `plugin` for `client`, if it signed in with that client.
    pub fn stored(&self, plugin: &PluginId, client: &Client) -> Result<Option<Tokens>, String> {
        let Some(text) = self.secrets.get(&secret_name(plugin, &client.provider))? else {
            return Ok(None);
        };
        let tokens: Tokens = match serde_json::from_str(&text) {
            Ok(tokens) => tokens,
            Err(error) => {
                log::warn!("forgot unreadable tokens of {plugin}: {error}");
                self.secrets
                    .delete(&secret_name(plugin, &client.provider))?;
                return Ok(None);
            }
        };
        Ok((tokens.client_id == client.client_id).then_some(tokens))
    }

    fn store(&self, plugin: &PluginId, provider: &str, tokens: &Tokens) -> Result<(), String> {
        let text = serde_json::to_string(tokens).map_err(|error| error.to_string())?;
        self.secrets.set(&secret_name(plugin, provider), &text)
    }

    /// Forgets `plugin`'s tokens for `provider`.
    pub fn sign_out(&self, plugin: &PluginId, provider: &str) -> Result<(), String> {
        self.secrets.delete(&secret_name(plugin, provider))
    }

    /// Runs the sign-in flow: opens the browser, waits for the user until `deadline`, and
    /// keeps the tokens.
    pub fn authorize(
        &self,
        plugin: &PluginId,
        client: &Client,
        agent: &dyn Agent,
        deadline: Instant,
    ) -> Result<Tokens, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("cannot wait for the sign-in: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        let verifier = random_text(64)?;
        let state = random_text(32)?;
        agent.open_url(&authorize_link(
            client,
            &redirect,
            &state,
            &challenge(&verifier),
        ))?;
        let code = match wait_for_callback(&listener, deadline)? {
            Callback::Code {
                state: answered, ..
            } if answered != state => {
                return Err("the sign-in answer did not match the request".into());
            }
            Callback::Code { code, .. } => code,
            Callback::Refused(reason) => return Err(format!("not signed in: {reason}")),
        };
        let response = agent.fetch(&token_request(
            &client.token_url,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect),
                ("client_id", &client.client_id),
                ("code_verifier", &verifier),
            ],
        ))?;
        let tokens = read_tokens(&response, &client.client_id, None)?;
        self.store(plugin, &client.provider, &tokens)?;
        Ok(tokens)
    }

    /// Trades the stored refresh token for new tokens.
    pub fn refresh(
        &self,
        plugin: &PluginId,
        client: &Client,
        agent: &dyn Agent,
    ) -> Result<Tokens, String> {
        let stored = self
            .stored(plugin, client)?
            .ok_or("the plugin is not signed in")?;
        let refresh = stored
            .refresh_token
            .clone()
            .ok_or("the provider gave no refresh token; sign in again")?;
        let response = agent.fetch(&token_request(
            &client.token_url,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("client_id", &client.client_id),
            ],
        ))?;
        match read_tokens(&response, &client.client_id, Some(&stored)) {
            Ok(tokens) => {
                self.store(plugin, &client.provider, &tokens)?;
                Ok(tokens)
            }
            Err(error) => {
                // A refused refresh token will not work later either.
                if (400..500).contains(&response.status) {
                    self.sign_out(plugin, &client.provider)?;
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::plugins::preferences::MemorySecrets;

    fn plugin() -> PluginId {
        PluginId::parse("com.example.oauth").expect("an ID")
    }

    fn client() -> Client {
        Client {
            provider: "example.com".into(),
            authorize_url: "https://auth.example.com/authorize".into(),
            token_url: "https://example.com/token".into(),
            client_id: "spellbar-test".into(),
            scope: Some("read write".into()),
            params: Map::new(),
        }
    }

    /// A browser that follows the redirect at once, and a provider that checks the verifier.
    struct FakeProvider {
        answer_state: Option<String>,
        requests: Mutex<Vec<HttpRequest>>,
        challenge: Mutex<Option<String>>,
    }

    impl Agent for FakeProvider {
        fn open_url(&self, url: &str) -> Result<(), String> {
            let query = url.split_once('?').map_or("", |(_, query)| query);
            let pairs = form_pairs(query);
            let get = |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
                    .expect(name)
            };
            assert_eq!(get("response_type"), "code");
            assert_eq!(get("code_challenge_method"), "S256");
            assert_eq!(get("scope"), "read write");
            *self.challenge.lock().expect("lock") = Some(get("code_challenge"));
            let redirect = get("redirect_uri");
            let state = self.answer_state.clone().unwrap_or_else(|| get("state"));
            let target = format!("{redirect}?code=the-code&state={}", form_encode(&state));
            std::thread::spawn(move || {
                let path = target.trim_start_matches("http://");
                let (address, path) = path.split_once('/').expect("a path");
                // The favicon first, as browsers do.
                for request in ["/favicon.ico".to_owned(), format!("/{path}")] {
                    let mut stream = TcpStream::connect(address).expect("connect");
                    write!(stream, "GET {request} HTTP/1.1\r\nHost: {address}\r\n\r\n")
                        .expect("write");
                    let mut answer = String::new();
                    let _ = std::io::Read::read_to_string(&mut stream, &mut answer);
                }
            });
            Ok(())
        }

        fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.requests.lock().expect("lock").push(request.clone());
            let form = form_pairs(&String::from_utf8_lossy(
                request.body.as_deref().unwrap_or_default(),
            ));
            let get = |name: &str| {
                form.iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            };
            let body = match get("grant_type").as_deref() {
                Some("authorization_code") => {
                    let verifier = get("code_verifier").expect("a verifier");
                    assert_eq!(
                        Some(challenge(&verifier)),
                        *self.challenge.lock().expect("lock"),
                        "the verifier matches the challenge"
                    );
                    assert_eq!(get("code").as_deref(), Some("the-code"));
                    r#"{"access_token":"a1","refresh_token":"r1","expires_in":3600,"token_type":"Bearer"}"#
                }
                Some("refresh_token") => {
                    assert_eq!(get("refresh_token").as_deref(), Some("r1"));
                    "access_token=a2&expires_in=10&token_type=bearer"
                }
                other => panic!("unexpected grant {other:?}"),
            };
            Ok(HttpResponse {
                url: request.url.clone(),
                status: 200,
                status_text: "OK".into(),
                headers: Vec::new(),
                body: body.as_bytes().to_vec(),
            })
        }
    }

    fn provider(answer_state: Option<&str>) -> FakeProvider {
        FakeProvider {
            answer_state: answer_state.map(str::to_owned),
            requests: Mutex::default(),
            challenge: Mutex::default(),
        }
    }

    #[test]
    fn signs_in_keeps_refreshes_and_forgets_tokens() {
        let oauth = OAuth {
            secrets: Arc::new(MemorySecrets::default()),
        };
        let agent = provider(None);
        let deadline = Instant::now() + Duration::from_secs(20);
        let tokens = oauth
            .authorize(&plugin(), &client(), &agent, deadline)
            .expect("signed in");
        assert_eq!(tokens.access_token, "a1");
        assert_eq!(tokens.refresh_token.as_deref(), Some("r1"));
        assert!(!tokens.expired(now()));
        assert_eq!(oauth.stored(&plugin(), &client()), Ok(Some(tokens)));

        // Another client of the same provider does not get them.
        let other = Client {
            client_id: "someone-else".into(),
            ..client()
        };
        assert_eq!(oauth.stored(&plugin(), &other), Ok(None));

        let refreshed = oauth
            .refresh(&plugin(), &client(), &agent)
            .expect("refreshed");
        assert_eq!(refreshed.access_token, "a2");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("r1"), "kept");
        assert!(refreshed.expired(now()), "10 s is within the margin");

        oauth
            .sign_out(&plugin(), "example.com")
            .expect("signed out");
        assert_eq!(oauth.stored(&plugin(), &client()), Ok(None));
    }

    #[test]
    fn refuses_an_answer_to_another_request() {
        let oauth = OAuth {
            secrets: Arc::new(MemorySecrets::default()),
        };
        let agent = provider(Some("forged"));
        let error = oauth
            .authorize(
                &plugin(),
                &client(),
                &agent,
                Instant::now() + Duration::from_secs(20),
            )
            .expect_err("refused");
        assert!(error.contains("did not match"), "{error}");
        assert!(
            agent.requests.lock().expect("lock").is_empty(),
            "no code was traded"
        );
    }

    #[test]
    fn checks_the_client() {
        assert_eq!(validate(&client()), Ok(()));
        let elsewhere = Client {
            token_url: "https://evil.example.org/token".into(),
            ..client()
        };
        assert!(validate(&elsewhere).is_err());
        let lookalike = Client {
            authorize_url: "https://notexample.com/authorize".into(),
            ..client()
        };
        assert!(validate(&lookalike).is_err());
        let plain = Client {
            authorize_url: "http://example.com/authorize".into(),
            ..client()
        };
        assert!(validate(&plain).is_err());
        let mut params = Map::new();
        params.insert("redirect_uri".into(), Value::String("x".into()));
        assert!(validate(&Client { params, ..client() }).is_err());
    }

    #[test]
    fn encodes_forms() {
        assert_eq!(form_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
        assert_eq!(form_decode("a+b%26c%3Dd%2F%C3%A9%"), "a b&c=d/é%");
        assert_eq!(
            form_pairs("code=x%20y&state=&flag"),
            [
                ("code".to_owned(), "x y".to_owned()),
                ("state".to_owned(), String::new()),
                ("flag".to_owned(), String::new()),
            ]
        );
        // RFC 7636 appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
