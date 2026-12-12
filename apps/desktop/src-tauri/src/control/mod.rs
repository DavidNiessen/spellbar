//! The control socket: how `spellbar <command>` reaches the running app (SET-7).
//!
//! The app listens on a local socket of the current user: a Unix domain socket in a private
//! folder (`$XDG_RUNTIME_DIR/spellbar/`, or a `0700` folder in the temporary folder) on Linux and
//! macOS, and a named pipe whose name carries the user name on Windows. Other users cannot
//! reach it: the folder is private, the app checks the peer's user ID on Unix, and a named
//! pipe's default access lets only its owner, administrators and the system write to it.
//!
//! Each connection carries one exchange of [`protocol`] messages. Fire-and-forget requests
//! (toggle, run, search, links) are answered as soon as they are under way; `choose` keeps the
//! connection open until the user chooses, and the client closing it cancels the choice.
//! `develop` (`spellbar dev` of the plugin CLI) is a session: the connection stays open while
//! the developer works, carrying reload requests one way and status and logs the other.
//! The single-instance plugin still forwards the arguments of a second launch; the socket adds
//! the answer channel that `choose` needs and spares the command line starting a webview
//! runtime just to hand over its arguments.

pub mod protocol;

use std::io::{self, BufReader, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Name, Stream};
use spellbar_builtins::choose::{Choice, ChoiceReceiver, ChooseOptions};
use spellbar_builtins::plugins::{DevStatus, PluginLog};

use self::protocol::{ClientMessage, DevelopMessage, Envelope, ServerMessage, VERSION};
use crate::links::{Origin, Request};

/// The lowercase product name, which names the socket folder and pipe.
const SLUG: &str = "spellbar";
/// File name of the socket inside its folder.
#[cfg(unix)]
const SOCKET_FILE: &str = "control.sock";

/// What the app does with control messages.
pub trait Handler: Send + Sync + 'static {
    /// Carries out a request. The error message is for the user.
    fn request(&self, request: Request, origin: Origin) -> Result<(), String>;

    /// Shows `choices` in the bar; the receiver gets the user's choice.
    fn choose(
        &self,
        choices: Vec<String>,
        options: ChooseOptions,
    ) -> Result<ChoiceReceiver, String>;

    /// Loads the plugin in `folder` until the session is dropped.
    fn develop(&self, folder: PathBuf) -> Result<Box<dyn Development>, String>;
}

/// A plugin folder loaded for development; dropping it unloads the plugin.
pub trait Development: Send {
    /// What the folder holds.
    fn status(&self) -> DevStatus;
    /// Loads the plugin again.
    fn reload(&self) -> DevStatus;
    /// The next line the plugin logs, waiting at most `timeout`.
    fn next_log(&self, timeout: Duration) -> Option<PluginLog>;
}

/// How often a development session looks for logs while nothing else happens.
const LOG_POLL: Duration = Duration::from_millis(50);

/// Where the app listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(windows)]
    pipe: String,
}

impl Endpoint {
    /// The current user's endpoint.
    pub fn for_current_user() -> Self {
        #[cfg(unix)]
        {
            let folder = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .map_or_else(
                    || std::env::temp_dir().join(format!("{SLUG}-{}", unix::user_id())),
                    |dir| dir.join(SLUG),
                );
            Self {
                path: folder.join(SOCKET_FILE),
            }
        }
        #[cfg(windows)]
        {
            let user: String = std::env::var("USERNAME")
                .unwrap_or_default()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect();
            Self {
                pipe: format!("{SLUG}-control-{user}"),
            }
        }
    }

    /// An endpoint at a socket path of its own, for tests.
    #[cfg(all(test, unix))]
    fn at(path: PathBuf) -> Self {
        Self { path }
    }

    fn name(&self) -> io::Result<Name<'_>> {
        #[cfg(unix)]
        {
            use interprocess::local_socket::GenericFilePath;
            self.path.as_path().to_fs_name::<GenericFilePath>()
        }
        #[cfg(windows)]
        {
            use interprocess::local_socket::GenericNamespaced;
            self.pipe.as_str().to_ns_name::<GenericNamespaced>()
        }
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(unix)]
        return write!(f, "{}", self.path.display());
        #[cfg(windows)]
        return write!(f, r"\\.\pipe\{}", self.pipe);
    }
}

/// Listens on `endpoint` on a thread of its own, handing every message to `handler`.
pub fn serve(endpoint: &Endpoint, handler: Arc<dyn Handler>) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(folder) = endpoint.path.parent() {
        unix::private_folder(folder)?;
    }
    let listener = ListenerOptions::new()
        .name(endpoint.name()?)
        // Single-instance makes this the only app; a socket left behind by a crash goes.
        .try_overwrite(true)
        .max_spin_time(Duration::from_secs(1))
        .create_sync()?;
    std::thread::Builder::new()
        .name("control".into())
        .spawn(move || {
            for connection in listener.incoming() {
                match connection {
                    Ok(stream) => {
                        let handler = Arc::clone(&handler);
                        let spawned = std::thread::Builder::new()
                            .name("control-client".into())
                            .spawn(move || serve_client(stream, handler.as_ref()));
                        if let Err(error) = spawned {
                            log::warn!("cannot answer a command line request: {error}");
                        }
                    }
                    Err(error) => {
                        log::warn!("control socket: {error}");
                        // Don't spin on a lasting error.
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        })?;
    Ok(())
}

fn serve_client(stream: Stream, handler: &dyn Handler) {
    #[cfg(unix)]
    if !unix::same_user(&stream) {
        log::warn!("refused a control connection from another user");
        return;
    }
    // Shared rather than split: `&Stream` reads and writes, also at the same time.
    let stream = Arc::new(stream);
    let mut send = &*stream;
    let envelope: Envelope = match protocol::read(BufReader::new(&*stream)) {
        Ok(envelope) => envelope,
        Err(error) => {
            log::warn!("unreadable command line request: {error}");
            let _ = protocol::write(
                &mut send,
                &ServerMessage::Failed {
                    message: format!("unreadable request: {error}"),
                },
            );
            return;
        }
    };
    if envelope.version == VERSION
        && let ClientMessage::Develop { folder } = envelope.message
    {
        develop(&stream, handler, folder);
        return;
    }
    let reply = if envelope.version == VERSION {
        answer(envelope.message, &stream, handler)
    } else {
        ServerMessage::Failed {
            message: format!(
                "this command (protocol {}) does not match the running app (protocol {VERSION}); \
                 restart the app",
                envelope.version
            ),
        }
    };
    if let Err(error) = protocol::write(&mut send, &reply) {
        log::debug!("the command line left before its answer: {error}");
    }
}

/// Serves a `develop` session until the client leaves.
fn develop(stream: &Arc<Stream>, handler: &dyn Handler, folder: PathBuf) {
    let mut send = &**stream;
    let session = match handler.develop(folder) {
        Ok(session) => session,
        Err(message) => {
            let _ = protocol::write(&mut send, &ServerMessage::Failed { message });
            return;
        }
    };
    if protocol::write(
        &mut send,
        &ServerMessage::Status {
            status: session.status(),
        },
    )
    .is_err()
    {
        return;
    }
    // The client's lines arrive on a thread of their own; the channel closes when it leaves.
    let (requests, received) = mpsc::channel();
    let reader = Arc::clone(stream);
    let spawned = std::thread::Builder::new()
        .name("control-develop".into())
        .spawn(move || {
            let mut lines = BufReader::new(&*reader);
            while let Ok(message) = protocol::read::<DevelopMessage>(&mut lines) {
                if requests.send(message).is_err() {
                    break;
                }
            }
        });
    if let Err(error) = spawned {
        log::warn!("cannot follow a development session: {error}");
        return;
    }
    loop {
        let reply = match received.recv_timeout(LOG_POLL) {
            Ok(DevelopMessage::Reload) => Some(ServerMessage::Status {
                status: session.reload(),
            }),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if let Some(reply) = reply
            && protocol::write(&mut send, &reply).is_err()
        {
            break;
        }
        let mut gone = false;
        while let Some(log) = session.next_log(Duration::ZERO) {
            if protocol::write(&mut send, &ServerMessage::Log { log }).is_err() {
                gone = true;
                break;
            }
        }
        if gone {
            break;
        }
    }
    log::info!("development session ended");
}

fn answer(message: ClientMessage, stream: &Arc<Stream>, handler: &dyn Handler) -> ServerMessage {
    match message {
        // Served as a session before it gets here.
        ClientMessage::Develop { .. } => ServerMessage::Failed {
            message: "unexpected development request".into(),
        },
        ClientMessage::Request { request, origin } => match handler.request(request, origin) {
            Ok(()) => ServerMessage::Done,
            Err(message) => ServerMessage::Failed { message },
        },
        ClientMessage::Choose {
            choices,
            prompt,
            multi,
        } => match handler.choose(choices, ChooseOptions { prompt, multi }) {
            Err(message) => ServerMessage::Failed { message },
            Ok(receiver) => {
                // The client sends nothing more; the connection ending means it gave up.
                let handle = receiver.handle();
                let stream = Arc::clone(stream);
                let watch = std::thread::Builder::new()
                    .name("control-watch".into())
                    .spawn(move || {
                        let mut buffer = [0_u8; 256];
                        while matches!((&*stream).read(&mut buffer), Ok(n) if n > 0) {}
                        handle.cancel();
                    });
                if let Err(error) = watch {
                    log::warn!("not watching the choosing program: {error}");
                }
                match receiver.wait() {
                    Choice::Chosen(lines) => ServerMessage::Chosen { lines },
                    Choice::Cancelled => ServerMessage::Cancelled,
                }
            }
        },
    }
}

/// Why the app could not be asked.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// Nothing listens: the app is not running (or too old to have the socket).
    #[error("the app is not running")]
    NotRunning(#[source] io::Error),
    /// The connection failed after it was made.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Sends one message to the app at `endpoint` and waits for the answer, at most `timeout`
/// (`None`: as long as it takes, for choices).
pub fn send(
    endpoint: &Endpoint,
    envelope: &Envelope,
    timeout: Option<Duration>,
) -> Result<ServerMessage, SendError> {
    let stream = Stream::connect(endpoint.name()?).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => SendError::NotRunning(error),
        _ => SendError::Io(error),
    })?;
    stream.set_recv_timeout(timeout)?;
    protocol::write(&stream, envelope)?;
    Ok(protocol::read(BufReader::new(&stream))?)
}

/// Whether an app listens at `endpoint`.
pub fn is_listening(endpoint: &Endpoint) -> bool {
    endpoint.name().and_then(Stream::connect).is_ok()
}

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::path::Path;

    use interprocess::local_socket::Stream;
    use interprocess::local_socket::traits::StreamCommon;

    /// The effective user ID of this process.
    pub fn user_id() -> u32 {
        // SAFETY: `geteuid` has no preconditions and cannot fail.
        unsafe { libc::geteuid() }
    }

    /// Creates `folder` readable only by this user, or checks that it already is: a socket
    /// in a folder others can write to could be replaced by theirs.
    pub fn private_folder(folder: &Path) -> io::Result<()> {
        match std::fs::DirBuilder::new().mode(0o700).create(folder) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = std::fs::symlink_metadata(folder)?;
        if !metadata.is_dir() || metadata.uid() != user_id() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a folder of this user", folder.display()),
            ));
        }
        if metadata.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    /// Whether the peer runs as this user.
    pub fn same_user(stream: &Stream) -> bool {
        stream
            .peer_creds()
            .ok()
            .and_then(|creds| creds.euid())
            .is_some_and(|uid| uid == user_id())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::Mutex;

    use spellbar_builtins::choose::{ChoiceHandle, ChooseView};
    use spellbar_core::ViewController as _;

    use super::*;

    /// Records requests; chooses by a script of its own.
    #[derive(Default)]
    struct Fake {
        requests: Mutex<Vec<(Request, Origin)>>,
        /// What `choose` does with the view: pick a row, or keep it open.
        pick: Option<&'static str>,
        open: Mutex<Vec<(ChooseView, ChoiceHandle)>>,
        /// Reloads of development sessions; the session that ended last sets `ended`.
        reloads: Arc<Mutex<usize>>,
        ended: Arc<Mutex<bool>>,
    }

    struct FakeDev {
        reloads: Arc<Mutex<usize>>,
        ended: Arc<Mutex<bool>>,
        logs: Mutex<mpsc::Receiver<PluginLog>>,
    }

    impl Development for FakeDev {
        fn status(&self) -> DevStatus {
            DevStatus {
                problems: vec!["none".into()],
                ..DevStatus::default()
            }
        }
        fn reload(&self) -> DevStatus {
            *self.reloads.lock().expect("lock") += 1;
            DevStatus {
                rendered: 1,
                ..DevStatus::default()
            }
        }
        fn next_log(&self, _timeout: Duration) -> Option<PluginLog> {
            self.logs.lock().expect("lock").try_recv().ok()
        }
    }

    impl Drop for FakeDev {
        fn drop(&mut self) {
            *self.ended.lock().expect("lock") = true;
        }
    }

    impl Handler for Fake {
        fn request(&self, request: Request, origin: Origin) -> Result<(), String> {
            if request == Request::Hide {
                return Err("cannot hide".into());
            }
            self.requests.lock().expect("lock").push((request, origin));
            Ok(())
        }

        fn choose(
            &self,
            choices: Vec<String>,
            options: ChooseOptions,
        ) -> Result<ChoiceReceiver, String> {
            let (mut view, receiver) = ChooseView::new(choices, options);
            if let Some(row) = self.pick {
                view.perform(row, "choose", &spellbar_core::ActionContext::default())
                    .map_err(|error| error.to_string())?;
            } else {
                let handle = receiver.handle();
                self.open.lock().expect("lock").push((view, handle));
            }
            Ok(receiver)
        }

        fn develop(&self, folder: PathBuf) -> Result<Box<dyn Development>, String> {
            if !folder.is_absolute() {
                return Err("not absolute".into());
            }
            let (sender, logs) = mpsc::channel();
            sender
                .send(PluginLog {
                    plugin: "acme.todo".into(),
                    level: "log".into(),
                    message: "started".into(),
                })
                .expect("send");
            Ok(Box::new(FakeDev {
                reloads: Arc::clone(&self.reloads),
                ended: Arc::clone(&self.ended),
                logs: Mutex::new(logs),
            }))
        }
    }

    fn endpoint(dir: &tempfile::TempDir) -> Endpoint {
        Endpoint::at(dir.path().join("sock").join(SOCKET_FILE))
    }

    fn serving(fake: Fake) -> (tempfile::TempDir, Endpoint, Arc<Fake>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let endpoint = endpoint(&dir);
        let fake = Arc::new(fake);
        serve(&endpoint, Arc::clone(&fake) as Arc<dyn Handler>).expect("serve");
        (dir, endpoint, fake)
    }

    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(5));

    #[test]
    fn requests_are_answered() {
        let (_dir, endpoint, fake) = serving(Fake::default());
        assert!(is_listening(&endpoint));
        let toggle = Envelope::new(ClientMessage::Request {
            request: Request::Toggle,
            origin: Origin::CommandLine,
        });
        assert_eq!(
            send(&endpoint, &toggle, TIMEOUT).expect("send"),
            ServerMessage::Done
        );
        let hide = Envelope::new(ClientMessage::Request {
            request: Request::Hide,
            origin: Origin::Link,
        });
        assert_eq!(
            send(&endpoint, &hide, TIMEOUT).expect("send"),
            ServerMessage::Failed {
                message: "cannot hide".into()
            }
        );
        assert_eq!(
            *fake.requests.lock().expect("lock"),
            [(Request::Toggle, Origin::CommandLine)]
        );
    }

    #[test]
    fn the_socket_folder_is_private() {
        let (dir, _endpoint, _fake) = serving(Fake::default());
        let mode = std::fs::metadata(dir.path().join("sock"))
            .expect("folder")
            .permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o700
        );
    }

    #[test]
    fn other_versions_are_refused() {
        let (_dir, endpoint, fake) = serving(Fake::default());
        let mut old = Envelope::new(ClientMessage::Request {
            request: Request::Show,
            origin: Origin::CommandLine,
        });
        old.version = VERSION + 1;
        let reply = send(&endpoint, &old, TIMEOUT).expect("send");
        assert!(matches!(reply, ServerMessage::Failed { message } if message.contains("restart")));
        assert!(fake.requests.lock().expect("lock").is_empty());
    }

    #[test]
    fn choices_come_back() {
        let (_dir, endpoint, _fake) = serving(Fake {
            pick: Some("1"),
            ..Fake::default()
        });
        let choose = Envelope::new(ClientMessage::Choose {
            choices: vec!["main".into(), "dev".into()],
            prompt: Some("Branch".into()),
            multi: false,
        });
        assert_eq!(
            send(&endpoint, &choose, None).expect("send"),
            ServerMessage::Chosen {
                lines: vec!["dev".into()]
            }
        );
    }

    #[test]
    fn closing_the_view_cancels_the_choice() {
        let (_dir, endpoint, fake) = serving(Fake::default());
        let closer = Arc::clone(&fake);
        let close = std::thread::spawn(move || {
            // Close the view once it is open, like the bar does on Escape.
            loop {
                if let Some((view, _handle)) = closer.open.lock().expect("lock").pop() {
                    drop(view);
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let choose = Envelope::new(ClientMessage::Choose {
            choices: vec!["a".into()],
            prompt: None,
            multi: false,
        });
        assert_eq!(
            send(&endpoint, &choose, None).expect("send"),
            ServerMessage::Cancelled
        );
        close.join().expect("closer");
    }

    #[test]
    fn a_client_that_leaves_cancels_the_choice() {
        let (_dir, endpoint, fake) = serving(Fake::default());
        let stream = Stream::connect(endpoint.name().expect("name")).expect("connect");
        protocol::write(
            &stream,
            &Envelope::new(ClientMessage::Choose {
                choices: vec!["a".into()],
                prompt: None,
                multi: false,
            }),
        )
        .expect("write");
        let handle = loop {
            if let Some((_, handle)) = fake.open.lock().expect("lock").first() {
                break handle.clone();
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(!handle.is_answered());
        drop(stream);
        for _ in 0..500 {
            if handle.is_answered() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the choice stayed open after the client left");
    }

    #[test]
    fn development_sessions_reload_and_stream_logs_until_the_client_leaves() {
        use std::io::BufReader;

        let (_dir, endpoint, fake) = serving(Fake::default());
        let stream = Stream::connect(endpoint.name().expect("name")).expect("connect");
        protocol::write(
            &stream,
            &Envelope::new(ClientMessage::Develop {
                folder: PathBuf::from("/plugins/todo"),
            }),
        )
        .expect("write");
        let mut lines = BufReader::new(&stream);
        let first: ServerMessage = protocol::read(&mut lines).expect("status");
        assert!(matches!(first, ServerMessage::Status { status } if status.problems == ["none"]));
        let log: ServerMessage = protocol::read(&mut lines).expect("log");
        assert!(matches!(log, ServerMessage::Log { log } if log.message == "started"));
        protocol::write(&stream, &DevelopMessage::Reload).expect("reload");
        let reloaded: ServerMessage = protocol::read(&mut lines).expect("status");
        assert!(matches!(reloaded, ServerMessage::Status { status } if status.rendered == 1));
        assert_eq!(*fake.reloads.lock().expect("lock"), 1);
        assert!(!*fake.ended.lock().expect("lock"));
        drop(lines);
        drop(stream);
        for _ in 0..500 {
            if *fake.ended.lock().expect("lock") {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the session outlived its client");
    }

    #[test]
    fn a_development_folder_that_cannot_load_fails() {
        let (_dir, endpoint, _fake) = serving(Fake::default());
        let develop = Envelope::new(ClientMessage::Develop {
            folder: PathBuf::from("relative"),
        });
        assert_eq!(
            send(&endpoint, &develop, TIMEOUT).expect("send"),
            ServerMessage::Failed {
                message: "not absolute".into()
            }
        );
    }

    #[test]
    fn nothing_listening_is_not_running() {
        let dir = tempfile::tempdir().expect("temp dir");
        let endpoint = endpoint(&dir);
        assert!(!is_listening(&endpoint));
        let toggle = Envelope::new(ClientMessage::Request {
            request: Request::Toggle,
            origin: Origin::CommandLine,
        });
        assert!(matches!(
            send(&endpoint, &toggle, TIMEOUT),
            Err(SendError::NotRunning(_))
        ));
    }

    #[test]
    fn a_stale_socket_is_replaced() {
        let dir = tempfile::tempdir().expect("temp dir");
        let endpoint = endpoint(&dir);
        unix::private_folder(endpoint.path.parent().expect("folder")).expect("folder");
        // A socket file nobody listens on, as a crash leaves it.
        drop(std::os::unix::net::UnixListener::bind(&endpoint.path).expect("bind"));
        assert!(!is_listening(&endpoint));
        serve(&endpoint, Arc::new(Fake::default())).expect("serve");
        assert!(is_listening(&endpoint));
    }
}
