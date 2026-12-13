//! The host APIs that reach beyond one call: `websocket.*`, `oauth.*` and `ai.*`. Each goes
//! through the broker like `fetch`: a WebSocket needs the `network` capability for its host,
//! signing in the `oauth` capability for the provider, and AI answers the `ai` capability.

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use spellbar_broker::{Broker, Decision, Request};
use spellbar_plugin::ipc::{ApiError, ApiErrorCode};
use spellbar_plugin::{Package, PluginId};

use super::api::{Api, failed, invalid, permission_result, text_param};
use super::oauth::{self, Client};
use super::streams::{self, LONGEST_WAIT};
use super::{HttpRequest, HttpResponse, PluginUi};

/// The number parameter `name`.
fn id_param(params: &Value, name: &str) -> Result<u64, ApiError> {
    params
        .get(name)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(format!("{name} must be a number")))
}

/// How long a read may wait: what the plugin asked, up to [`LONGEST_WAIT`].
fn wait_param(params: &Value) -> Duration {
    params
        .get("wait")
        .and_then(Value::as_u64)
        .map_or(LONGEST_WAIT, |ms| {
            Duration::from_millis(ms).min(LONGEST_WAIT)
        })
}

/// The browser and the network, for the sign-in flow.
struct UiAgent<'a>(&'a dyn PluginUi);

impl oauth::Agent for UiAgent<'_> {
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.0.open_url(url)
    }

    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.0.fetch(request)
    }
}

/// The parts of tokens a plugin gets.
fn tokens_value(tokens: &oauth::Tokens) -> Value {
    json!({
        "accessToken": tokens.access_token,
        "refreshToken": tokens.refresh_token,
        "expiresAt": tokens.expires_at,
        "scope": tokens.scope,
        "tokenType": tokens.token_type,
        "idToken": tokens.id_token,
    })
}

impl Api {
    /// Forgets what `plugin`'s runtime had open: its sockets close and its answers stop.
    pub fn runtime_gone(&self, plugin: &PluginId) {
        self.sockets.close_all(plugin);
        for call in self.answers.cancel_all(plugin) {
            self.ui.ai_cancel(call);
        }
    }

    /// `websocket.connect`, `.send`, `.receive` and `.close`.
    pub(super) fn websocket(
        &self,
        plugin: &PluginId,
        package: &Package,
        method: &str,
        params: &Value,
    ) -> Result<Value, ApiError> {
        let not_open = |message: String| ApiError::new(ApiErrorCode::InvalidArgument, message);
        match method {
            "websocket.connect" => {
                let url = text_param(params, "url")?;
                let target = streams::socket_url(&url)
                    .ok_or_else(|| invalid(format!("{url:?} must be a ws or wss URL")))?;
                let protocols: Vec<String> = params
                    .get("protocols")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                if self.sockets.count(plugin) >= streams::MAX_SOCKETS {
                    return Err(failed(format!(
                        "a plugin can keep {} WebSocket connections open",
                        streams::MAX_SOCKETS
                    )));
                }
                let request = Request::Network {
                    host: target.host.clone(),
                    port: target.port,
                };
                let decision = self.authorize(plugin, package, &request);
                let mut entry = Broker::entry(plugin, &request, decision);
                entry.method = Some("WEBSOCKET".into());
                if decision != Decision::Allowed {
                    self.broker.record(&entry);
                    return permission_result(decision, &request).map(|()| Value::Null);
                }
                let result = self.sockets.connect(plugin, &url, &target, &protocols);
                match &result {
                    Ok(_) => entry.status = Some(101),
                    Err(error) => entry.error = Some(error.chars().take(200).collect()),
                }
                self.broker.record(&entry);
                let connected = result.map_err(failed)?;
                Ok(json!({ "id": connected.id, "protocol": connected.protocol }))
            }
            "websocket.send" => {
                let id = id_param(params, "id")?;
                let sent = match (params.get("text"), params.get("binary")) {
                    (Some(Value::String(text)), None) => {
                        self.sockets.send_text(plugin, id, text.clone())
                    }
                    (None, Some(Value::String(data))) => {
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .map_err(|_| invalid("binary must be base64"))?;
                        self.sockets.send_binary(plugin, id, bytes)
                    }
                    _ => return Err(invalid("send either text or binary")),
                };
                sent.map(|()| Value::Null).map_err(not_open)
            }
            "websocket.receive" => {
                let id = id_param(params, "id")?;
                let taken = self
                    .sockets
                    .receive(plugin, id, wait_param(params))
                    .map_err(not_open)?;
                Ok(json!({ "events": taken.events, "closed": taken.closed }))
            }
            "websocket.close" => {
                let id = id_param(params, "id")?;
                let code = match params.get("code").and_then(Value::as_u64) {
                    None => 1000,
                    Some(code @ (1000 | 3000..=4999)) => {
                        u16::try_from(code).map_err(|_| invalid("code is out of range"))?
                    }
                    Some(_) => return Err(invalid("code must be 1000 or from 3000 to 4999")),
                };
                let reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if reason.len() > 123 {
                    return Err(invalid("reason can be up to 123 bytes"));
                }
                self.sockets.close(plugin, id, code, reason);
                Ok(Value::Null)
            }
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("{method} is not a host API"),
            )),
        }
    }

    /// `oauth.authorize`, `.tokens`, `.refresh` and `.signOut`.
    pub(super) fn oauth_call(
        &self,
        plugin: &PluginId,
        package: &Package,
        method: &str,
        params: &Value,
    ) -> Result<Value, ApiError> {
        let client: Client = serde_json::from_value(
            params
                .get("client")
                .cloned()
                .ok_or_else(|| invalid("client must be given"))?,
        )
        .map_err(|error| invalid(format!("client: {error}")))?;
        oauth::validate(&client).map_err(invalid)?;
        self.check(
            plugin,
            package,
            &Request::OAuth {
                provider: client.provider.to_ascii_lowercase(),
            },
        )?;
        let agent = UiAgent(self.ui.as_ref());
        match method {
            "oauth.authorize" => {
                // The browser opens: only for a command the user started, or while the bar
                // shows the plugin's view (which loads its data outside a call).
                let user = match self.current(plugin) {
                    Some((_, user)) => user,
                    None => self.shows_bar_view(plugin),
                };
                if !user {
                    return Err(failed(
                        "signing in needs a command the user started; check `tokens()` first",
                    ));
                }
                self.oauth
                    .authorize(
                        plugin,
                        &client,
                        &agent,
                        Instant::now() + oauth::SIGN_IN_TIMEOUT,
                    )
                    .map(|tokens| tokens_value(&tokens))
                    .map_err(failed)
            }
            "oauth.tokens" => {
                let stored = self.oauth.stored(plugin, &client).map_err(failed)?;
                let tokens = match stored {
                    // Expired tokens are refreshed on the way, when they can be.
                    Some(tokens)
                        if tokens.expired(oauth::now()) && tokens.refresh_token.is_some() =>
                    {
                        match self.oauth.refresh(plugin, &client, &agent) {
                            Ok(tokens) => Some(tokens),
                            // A refused refresh signed the plugin out: it signs in again.
                            Err(_)
                                if self.oauth.stored(plugin, &client).ok().flatten().is_none() =>
                            {
                                None
                            }
                            Err(error) => return Err(failed(error)),
                        }
                    }
                    other => other,
                };
                Ok(tokens.as_ref().map_or(Value::Null, tokens_value))
            }
            "oauth.refresh" => self
                .oauth
                .refresh(plugin, &client, &agent)
                .map(|tokens| tokens_value(&tokens))
                .map_err(failed),
            "oauth.signOut" => self
                .oauth
                .sign_out(plugin, &client.provider)
                .map(|()| Value::Null)
                .map_err(failed),
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("{method} is not a host API"),
            )),
        }
    }

    /// `ai.ask`, `.next` and `.cancel`.
    pub(super) fn ai_call(
        &self,
        plugin: &PluginId,
        package: &Package,
        method: &str,
        params: &Value,
    ) -> Result<Value, ApiError> {
        match method {
            "ai.ask" => {
                let ask: super::ai::Ask = serde_json::from_value(params.clone())
                    .map_err(|error| invalid(error.to_string()))?;
                let request = ask.request().map_err(invalid)?;
                self.check(plugin, package, &Request::Ai)?;
                let id = self
                    .answers
                    .start(plugin, |sink| self.ui.ai_generate(request, sink))
                    .map_err(failed)?;
                Ok(json!({ "id": id }))
            }
            "ai.next" => {
                let id = id_param(params, "id")?;
                self.answers
                    .next(plugin, id, wait_param(params))
                    .map_err(failed)
            }
            "ai.cancel" => {
                let id = id_param(params, "id")?;
                if let Some(call) = self.answers.cancel(plugin, id) {
                    self.ui.ai_cancel(call);
                }
                Ok(Value::Null)
            }
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("{method} is not a host API"),
            )),
        }
    }
}
