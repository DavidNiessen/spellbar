//! The portal's `GlobalShortcuts` interface over the session bus.
//!
//! Every portal call that needs an answer returns a request object and answers later with its
//! `Response` signal; the request's path is known in advance (the connection's name and a
//! token of ours), so the signal is subscribed to before the call. One listener thread hears
//! `Activated` for the whole connection and passes presses of the current session on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{BoundShortcut, ShortcutRequest};
use crate::{Error, Result};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// Request and session tokens: unique within the process.
static TOKENS: AtomicU32 = AtomicU32::new(0);

fn token(kind: &str) -> String {
    format!(
        "spellbar_{kind}_{}_{}",
        std::process::id(),
        TOKENS.fetch_add(1, Ordering::Relaxed)
    )
}

/// What a press calls.
type OnPress = Box<dyn Fn(&str) + Send + Sync>;

pub(super) fn available() -> bool {
    if !crate::clipboard::is_wayland() {
        return false;
    }
    Connection::session()
        .and_then(|connection| version(&connection))
        .inspect_err(|error| log::debug!("no global shortcuts portal: {error}"))
        .is_ok()
}

/// The interface's version; an error when the portal does not have it.
fn version(connection: &Connection) -> zbus::Result<u32> {
    Proxy::new(connection, PORTAL, PORTAL_PATH, INTERFACE)?.get_property("version")
}

fn os_error(api: &'static str) -> impl Fn(zbus::Error) -> Error {
    move |error| Error::os(api, error)
}

pub(super) struct Session {
    connection: Connection,
    version: u32,
    /// The session the shortcuts are bound in; replaced when a bind needs a new one.
    current: Arc<Mutex<Option<OwnedObjectPath>>>,
}

impl Session {
    pub(super) fn open(app_id: &str, on_press: OnPress) -> Result<Self> {
        if !crate::clipboard::is_wayland() {
            return Err(Error::unsupported(
                "the global shortcuts portal outside Wayland",
            ));
        }
        let connection = Connection::session().map_err(os_error("session bus"))?;
        Self::open_on(connection, app_id, on_press)
    }

    /// Opens a session on `connection`, which must reach the desktop portal.
    fn open_on(connection: Connection, app_id: &str, on_press: OnPress) -> Result<Self> {
        register(&connection, app_id);
        let version = version(&connection).map_err(|error| {
            log::info!("the desktop portal has no global shortcuts: {error}");
            Error::unsupported("global shortcuts: the desktop portal does not offer them")
        })?;
        let current = Arc::new(Mutex::new(None));
        listen(&connection, Arc::clone(&current), on_press)?;
        let session = Self {
            connection,
            version,
            current,
        };
        let path = session
            .create()
            .map_err(os_error("GlobalShortcuts.CreateSession"))?;
        *session.lock() = Some(path);
        Ok(session)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<OwnedObjectPath>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Creates a session and returns its path.
    fn create(&self) -> zbus::Result<OwnedObjectPath> {
        let session_token = token("session");
        let (_, results) = self.request("CreateSession", |mut options| {
            options.insert("session_handle_token", Value::from(session_token.clone()));
            self.connection.call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(INTERFACE),
                "CreateSession",
                &(options,),
            )
        })?;
        let handle = results
            .get("session_handle")
            .ok_or_else(|| zbus::Error::Failure("the portal named no session".into()))?;
        // Older portals answer with a string, newer ones with an object path.
        let path = match &**handle {
            Value::ObjectPath(path) => OwnedObjectPath::from(path.clone()),
            Value::Str(text) => OwnedObjectPath::try_from(text.as_str())?,
            other => {
                return Err(zbus::Error::Failure(format!(
                    "the portal named the session as {other:?}"
                )));
            }
        };
        log::info!("global shortcuts session {}", path.as_str());
        Ok(path)
    }

    /// Calls a method that answers through a request object, and waits for the answer.
    /// `call` gets the options with the request's `handle_token` set.
    fn request<'a>(
        &self,
        method: &'static str,
        call: impl FnOnce(HashMap<&'a str, Value<'a>>) -> zbus::Result<zbus::Message>,
    ) -> zbus::Result<(u32, HashMap<String, OwnedValue>)> {
        let handle_token = token("request");
        let sender = self
            .connection
            .unique_name()
            .map(|name| name.trim_start_matches(':').replace('.', "_"))
            .ok_or_else(|| zbus::Error::Failure("the session bus gave no name".into()))?;
        let request_path = format!("{PORTAL_PATH}/request/{sender}/{handle_token}");
        // Listen before asking, so a quick answer is not missed.
        let request = Proxy::new(&self.connection, PORTAL, request_path, REQUEST)?;
        let mut responses = request.receive_signal("Response")?;
        let mut options = HashMap::new();
        options.insert("handle_token", Value::from(handle_token));
        call(options)?;
        let message = responses
            .next()
            .ok_or_else(|| zbus::Error::Failure(format!("{method} got no answer")))?;
        message.body().deserialize()
    }

    pub(super) fn bind(&self, shortcuts: &[ShortcutRequest]) -> Result<Vec<BoundShortcut>> {
        let current = self.lock().clone();
        let first = match current {
            Some(path) => self.bind_in(&path, shortcuts),
            None => Err(BindError::Session),
        };
        match first {
            Ok(bound) => Ok(bound),
            Err(BindError::Cancelled) => Err(Error::os(
                "GlobalShortcuts.BindShortcuts",
                "the shortcuts were not confirmed",
            )),
            // Desktops let a session bind once: start a new one and bind there.
            Err(BindError::Session | BindError::Failed(_)) => {
                if let Some(old) = self.lock().take() {
                    self.close(&old);
                }
                let path = self
                    .create()
                    .map_err(os_error("GlobalShortcuts.CreateSession"))?;
                *self.lock() = Some(path.clone());
                self.bind_in(&path, shortcuts).map_err(|error| match error {
                    BindError::Cancelled => Error::os(
                        "GlobalShortcuts.BindShortcuts",
                        "the shortcuts were not confirmed",
                    ),
                    BindError::Session => Error::os("GlobalShortcuts.BindShortcuts", "no session"),
                    BindError::Failed(error) => Error::os("GlobalShortcuts.BindShortcuts", error),
                })
            }
        }
    }

    fn bind_in(
        &self,
        session: &OwnedObjectPath,
        shortcuts: &[ShortcutRequest],
    ) -> std::result::Result<Vec<BoundShortcut>, BindError> {
        let list: Vec<(&str, HashMap<&str, Value<'_>>)> = shortcuts
            .iter()
            .map(|shortcut| {
                let mut properties = HashMap::new();
                properties.insert("description", Value::from(shortcut.description.as_str()));
                properties.insert(
                    "preferred_trigger",
                    Value::from(shortcut.preferred_trigger.as_str()),
                );
                (shortcut.id.as_str(), properties)
            })
            .collect();
        let (response, results) = self
            .request("BindShortcuts", |options| {
                self.connection.call_method(
                    Some(PORTAL),
                    PORTAL_PATH,
                    Some(INTERFACE),
                    "BindShortcuts",
                    &(session, &list, "", options),
                )
            })
            .map_err(BindError::Failed)?;
        match response {
            0 => {}
            1 => return Err(BindError::Cancelled),
            _ => {
                return Err(BindError::Failed(zbus::Error::Failure(
                    "the portal could not bind the shortcuts".into(),
                )));
            }
        }
        let bound = results
            .get("shortcuts")
            .map(bound_shortcuts)
            .unwrap_or_default();
        for shortcut in &bound {
            log::info!(
                "the desktop bound {} to {}",
                shortcut.id,
                shortcut.trigger.as_deref().unwrap_or("no key yet")
            );
        }
        Ok(bound)
    }

    pub(super) fn configure(&self) -> Result<()> {
        if self.version < 2 {
            return Err(Error::unsupported(
                "opening the desktop's shortcut settings needs version 2 of the portal",
            ));
        }
        let session = self
            .lock()
            .clone()
            .ok_or_else(|| Error::os("GlobalShortcuts.ConfigureShortcuts", "no session"))?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        self.connection
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(INTERFACE),
                "ConfigureShortcuts",
                &(&session, "", options),
            )
            .map_err(os_error("GlobalShortcuts.ConfigureShortcuts"))?;
        Ok(())
    }

    fn close(&self, session: &OwnedObjectPath) {
        if let Err(error) =
            self.connection
                .call_method(Some(PORTAL), session.as_str(), Some(SESSION), "Close", &())
        {
            log::debug!("could not close {}: {error}", session.as_str());
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(session) = self.lock().take() {
            self.close(&session);
        }
    }
}

/// Why a bind did not happen.
enum BindError {
    /// There is no session to bind in.
    Session,
    /// The user dismissed the desktop's dialog.
    Cancelled,
    /// The portal refused or failed.
    Failed(zbus::Error),
}

/// The `shortcuts` of a `BindShortcuts` answer: `a(sa{sv})`.
fn bound_shortcuts(value: &OwnedValue) -> Vec<BoundShortcut> {
    let Value::Array(array) = &**value else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|entry| {
            let Value::Structure(structure) = entry else {
                return None;
            };
            let fields = structure.fields();
            let Some(Value::Str(id)) = fields.first() else {
                return None;
            };
            let trigger = match fields.get(1) {
                Some(Value::Dict(properties)) => properties
                    .get::<&str, &str>(&"trigger_description")
                    .ok()
                    .flatten()
                    .map(str::to_owned),
                _ => None,
            };
            Some(BoundShortcut {
                id: id.to_string(),
                trigger: trigger.filter(|trigger| !trigger.is_empty()),
            })
        })
        .collect()
}

/// Tells the portal which application this is, for a host application that is not
/// sandboxed (xdg-desktop-portal 1.19 and later). Without it the portal guesses from the
/// process, and desktops may refuse shortcuts of an application they cannot name.
fn register(connection: &Connection, app_id: &str) {
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    if let Err(error) = connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(REGISTRY),
        "Register",
        &(app_id, options),
    ) {
        log::debug!("the portal did not take the application ID: {error}");
    }
}

/// Starts the thread that hears presses and hands those of the current session to
/// `on_press`.
fn listen(
    connection: &Connection,
    current: Arc<Mutex<Option<OwnedObjectPath>>>,
    on_press: OnPress,
) -> Result<()> {
    let proxy = Proxy::new(connection, PORTAL, PORTAL_PATH, INTERFACE)
        .map_err(os_error("GlobalShortcuts"))?;
    let activated = proxy
        .receive_signal("Activated")
        .map_err(os_error("GlobalShortcuts.Activated"))?;
    std::thread::Builder::new()
        .name("portal-shortcuts".into())
        .spawn(move || {
            for message in activated {
                let body = message.body();
                let parsed: zbus::Result<(
                    OwnedObjectPath,
                    String,
                    u64,
                    HashMap<String, OwnedValue>,
                )> = body.deserialize();
                let (session, id, _timestamp, _options) = match parsed {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        log::warn!("a shortcut press could not be read: {error}");
                        continue;
                    }
                };
                let ours = current
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|path| *path == session);
                if ours {
                    on_press(&id);
                }
            }
            log::debug!("the global shortcuts listener stopped");
        })
        .map_err(|error| Error::os("spawn the shortcut listener", error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Against a private bus with a portal of the tests' own. Skipped where `dbus-daemon` is
    //! not installed.

    #![allow(
        clippy::needless_pass_by_value,
        clippy::unused_self,
        clippy::used_underscore_binding,
        reason = "the methods of the portal, with the arguments zbus hands over"
    )]

    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use zbus::blocking::connection::Builder;
    use zbus::message::Header;

    use super::*;

    const CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#;

    struct Bus {
        daemon: Child,
        address: String,
        _dir: tempfile::TempDir,
    }

    impl Bus {
        fn start() -> Option<Self> {
            let dir = tempfile::tempdir().expect("temp dir");
            let config = dir.path().join("bus.conf");
            std::fs::write(&config, CONFIG).expect("write the bus config");
            let mut daemon = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .inspect_err(|error| eprintln!("skipped, no dbus-daemon: {error}"))
                .ok()?;
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().expect("piped"))
                .read_line(&mut address)
                .expect("read the bus address");
            Some(Self {
                daemon,
                address: address.trim().to_owned(),
                _dir: dir,
            })
        }

        fn connect(&self) -> Connection {
            Builder::address(self.address.as_str())
                .expect("address")
                .method_timeout(Duration::from_secs(5))
                .build()
                .expect("connect to the private bus")
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    /// What the test portal saw and needs to answer.
    #[derive(Default)]
    struct State {
        /// Its own connection, to send answers on.
        connection: Option<Connection>,
        sessions: Vec<String>,
        /// Sessions that bound already; a second bind in one is refused, as desktops do.
        bound: Vec<String>,
        /// The shortcuts of the last bind: ID and preferred trigger.
        shortcuts: Vec<(String, String)>,
    }

    struct Portal {
        state: Arc<Mutex<State>>,
    }

    fn sender_of(header: &Header<'_>) -> String {
        header
            .sender()
            .map(|name| name.trim_start_matches(':').replace('.', "_"))
            .unwrap_or_default()
    }

    fn text(options: &HashMap<String, OwnedValue>, key: &str) -> String {
        options
            .get(key)
            .and_then(|value| String::try_from(value.try_clone().ok()?).ok())
            .unwrap_or_default()
    }

    impl Portal {
        /// Answers a request on its object, from another thread, as a portal does later.
        fn answer(&self, request: String, results: HashMap<String, OwnedValue>) {
            let connection = self
                .state
                .lock()
                .expect("lock")
                .connection
                .clone()
                .expect("the portal's connection");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                connection
                    .emit_signal(
                        None::<&str>,
                        request.as_str(),
                        REQUEST,
                        "Response",
                        &(0u32, results),
                    )
                    .expect("answer");
            });
        }
    }

    #[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
    impl Portal {
        #[zbus(property, name = "version")]
        fn version(&self) -> u32 {
            1
        }

        fn create_session(
            &self,
            #[zbus(header)] header: Header<'_>,
            options: HashMap<String, OwnedValue>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let sender = sender_of(&header);
            let request = format!(
                "{PORTAL_PATH}/request/{sender}/{}",
                text(&options, "handle_token")
            );
            let session = format!(
                "{PORTAL_PATH}/session/{sender}/{}",
                text(&options, "session_handle_token")
            );
            self.state
                .lock()
                .expect("lock")
                .sessions
                .push(session.clone());
            let mut results = HashMap::new();
            results.insert(
                "session_handle".to_owned(),
                OwnedValue::try_from(Value::from(session)).expect("a value"),
            );
            self.answer(request.clone(), results);
            OwnedObjectPath::try_from(request)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
        }

        fn bind_shortcuts(
            &self,
            #[zbus(header)] header: Header<'_>,
            session_handle: OwnedObjectPath,
            shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
            _parent_window: String,
            options: HashMap<String, OwnedValue>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let session = session_handle.as_str().to_owned();
            {
                let mut state = self.state.lock().expect("lock");
                if state.bound.contains(&session) {
                    return Err(zbus::fdo::Error::Failed("already bound".into()));
                }
                state.bound.push(session);
                state.shortcuts = shortcuts
                    .iter()
                    .map(|(id, properties)| (id.clone(), text(properties, "preferred_trigger")))
                    .collect();
            }
            let request = format!(
                "{PORTAL_PATH}/request/{}/{}",
                sender_of(&header),
                text(&options, "handle_token")
            );
            let bound: Vec<(String, HashMap<String, Value<'_>>)> = shortcuts
                .iter()
                .map(|(id, properties)| {
                    let mut described = HashMap::new();
                    described.insert(
                        "trigger_description".to_owned(),
                        Value::from(text(properties, "preferred_trigger").to_uppercase()),
                    );
                    (id.clone(), described)
                })
                .collect();
            let mut results = HashMap::new();
            results.insert(
                "shortcuts".to_owned(),
                OwnedValue::try_from(Value::from(bound)).expect("a value"),
            );
            self.answer(request.clone(), results);
            OwnedObjectPath::try_from(request)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
        }
    }

    fn serve(bus: &Bus) -> Arc<Mutex<State>> {
        let state = Arc::new(Mutex::new(State::default()));
        let connection = Builder::address(bus.address.as_str())
            .expect("address")
            .serve_at(
                PORTAL_PATH,
                Portal {
                    state: Arc::clone(&state),
                },
            )
            .expect("serve")
            .name(PORTAL)
            .expect("name")
            .build()
            .expect("start the portal");
        state.lock().expect("lock").connection = Some(connection);
        state
    }

    fn request(id: &str, trigger: &str) -> ShortcutRequest {
        ShortcutRequest {
            id: id.to_owned(),
            description: format!("Run {id}"),
            preferred_trigger: trigger.to_owned(),
        }
    }

    #[test]
    fn binds_shortcuts_and_hears_presses_of_its_session() {
        let Some(bus) = Bus::start() else { return };
        let portal = serve(&bus);
        let (sender, presses) = mpsc::channel();
        let sender = Mutex::new(sender);
        let session = Session::open_on(
            bus.connect(),
            "io.example.Test",
            Box::new(move |id| {
                sender
                    .lock()
                    .expect("lock")
                    .send(id.to_owned())
                    .expect("send");
            }),
        )
        .expect("a session");

        let bound = session
            .bind(&[request("bar", "ALT+space"), request("item:1", "CTRL+ALT+t")])
            .expect("bound");
        assert_eq!(
            bound,
            [
                BoundShortcut {
                    id: "bar".into(),
                    trigger: Some("ALT+SPACE".into())
                },
                BoundShortcut {
                    id: "item:1".into(),
                    trigger: Some("CTRL+ALT+T".into())
                },
            ]
        );

        // A press in our session reaches the callback; one in another session does not.
        let (connection, first) = {
            let state = portal.lock().expect("lock");
            (
                state.connection.clone().expect("connection"),
                state.sessions[0].clone(),
            )
        };
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        let press = |session: &str, id: &str| {
            connection
                .emit_signal(
                    None::<&str>,
                    PORTAL_PATH,
                    INTERFACE,
                    "Activated",
                    &(
                        OwnedObjectPath::try_from(session).expect("a path"),
                        id,
                        0u64,
                        &options,
                    ),
                )
                .expect("press");
        };
        press(&format!("{PORTAL_PATH}/session/other/x"), "bar");
        press(&first, "item:1");
        assert_eq!(
            presses
                .recv_timeout(Duration::from_secs(5))
                .expect("a press"),
            "item:1"
        );

        // Binding again needs a new session, which the presses then come from.
        session
            .bind(&[request("bar", "LOGO+space")])
            .expect("bound again");
        let second = {
            let state = portal.lock().expect("lock");
            assert_eq!(state.sessions.len(), 2);
            assert_eq!(
                state.shortcuts,
                [("bar".to_owned(), "LOGO+space".to_owned())]
            );
            state.sessions[1].clone()
        };
        press(&first, "bar");
        press(&second, "bar");
        assert_eq!(
            presses
                .recv_timeout(Duration::from_secs(5))
                .expect("a press"),
            "bar"
        );
        assert!(presses.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(session.configure().is_err(), "version 1 cannot configure");
    }
}
