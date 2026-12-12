//! Notifications on Linux and the BSDs, through the freedesktop notification server on the
//! session bus.
//!
//! One connection is kept for every notification: servers such as GNOME Shell close a
//! notification once the connection that sent it goes away. It is opened on first use and
//! dropped after a failure, so a session bus that restarted is found again.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::zvariant::Value;

use super::{Availability, Notification};
use crate::{Error, Result};

/// Bus name, object path and interface of the Desktop Notifications Specification.
const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const INTERFACE: &str = "org.freedesktop.Notifications";

/// How long a call may take. The bus may have to start a notification server first.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The connection notifications are sent on, once opened.
static CONNECTION: Mutex<Option<Connection>> = Mutex::new(None);

fn kept() -> MutexGuard<'static, Option<Connection>> {
    CONNECTION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The kept connection, opened now if there is none.
fn connection() -> zbus::Result<Connection> {
    let mut kept = kept();
    if let Some(connection) = kept.as_ref() {
        return Ok(connection.clone());
    }
    let connection = Builder::session()?.method_timeout(TIMEOUT).build()?;
    *kept = Some(connection.clone());
    Ok(connection)
}

/// Drops the kept connection after it failed; the next call opens a new one.
fn forget() {
    kept().take();
}

pub(super) fn availability() -> Availability {
    match connection().and_then(|connection| has_server(&connection)) {
        Ok(true) => Availability::Available,
        Ok(false) => Availability::Unavailable,
        Err(error) => {
            log::debug!("cannot ask the session bus for a notification server: {error}");
            forget();
            Availability::Unavailable
        }
    }
}

pub(super) fn send(notification: &Notification<'_>) -> Result<u32> {
    let sent = connection().and_then(|connection| send_on(&connection, notification));
    sent.map_err(|error| {
        forget();
        Error::Os {
            api: "org.freedesktop.Notifications.Notify",
            message: error.to_string(),
        }
    })
}

/// Whether a notification server owns its name on the bus of `connection`, or the bus can
/// start one when a notification is sent.
fn has_server(connection: &Connection) -> zbus::Result<bool> {
    let bus = DBusProxy::new(connection)?;
    Ok(bus.name_has_owner(NAME.try_into()?)?
        || bus
            .list_activatable_names()?
            .iter()
            .any(|name| name.as_str() == NAME))
}

/// Sends `notification` on `connection`; the server's id for it.
fn send_on(connection: &Connection, notification: &Notification<'_>) -> zbus::Result<u32> {
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    if let Some(sound) = notification.sound {
        hints.insert("sound-name", Value::from(sound));
    }
    let actions: &[&str] = &[];
    connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Notify",
            &(
                notification.app_name,
                0u32,
                "",
                notification.title,
                notification.body,
                actions,
                hints,
                // The server's default timeout.
                -1i32,
            ),
        )?
        .body()
        .deserialize()
}

#[cfg(test)]
mod tests {
    //! Against a private bus started for each test, with a notification server of the tests'
    //! own where one is needed. Skipped where `dbus-daemon` is not installed.

    // The code zbus generates for the test server reads the arguments it leaves unused.
    #![allow(clippy::used_underscore_binding)]

    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;

    use super::*;

    /// Everything allowed, nothing activatable: a bus with no notification server unless a
    /// test starts one.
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

    /// What the test server received: app name, title, body and sound.
    type Received = Arc<Mutex<Vec<(String, String, String, Option<String>)>>>;

    struct Server {
        received: Received,
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::needless_pass_by_value,
        reason = "the method of the specification, with the arguments zbus hands over"
    )]
    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Server {
        fn notify(
            &self,
            app_name: String,
            _replaces_id: u32,
            _app_icon: String,
            summary: String,
            body: String,
            _actions: Vec<String>,
            hints: HashMap<String, zbus::zvariant::OwnedValue>,
            _expire_timeout: i32,
        ) -> u32 {
            let sound = hints
                .get("sound-name")
                .and_then(|value| String::try_from(value.clone()).ok());
            let mut received = self.received.lock().expect("lock");
            received.push((app_name, summary, body, sound));
            u32::try_from(received.len()).expect("few notifications")
        }
    }

    fn serve(bus: &Bus) -> (Connection, Received) {
        let received = Received::default();
        let server = Builder::address(bus.address.as_str())
            .expect("address")
            .serve_at(
                PATH,
                Server {
                    received: Arc::clone(&received),
                },
            )
            .expect("serve")
            .name(NAME)
            .expect("name")
            .build()
            .expect("start the notification server");
        (server, received)
    }

    const TIMER: Notification<'static> = Notification {
        app_name: "Spellbar",
        title: "Tea",
        body: "5 min is up.",
        sound: Some("alarm-clock-elapsed"),
    };

    #[test]
    fn a_bus_without_a_notification_server_cannot_show_notifications() {
        let Some(bus) = Bus::start() else { return };
        let connection = bus.connect();
        assert!(!has_server(&connection).expect("the bus answers"));
        assert!(send_on(&connection, &TIMER).is_err());
    }

    #[test]
    fn notifications_go_to_the_server_on_the_bus_while_it_runs() {
        let Some(bus) = Bus::start() else { return };
        let connection = bus.connect();
        let (server, received) = serve(&bus);

        assert!(has_server(&connection).expect("the bus answers"));
        assert_eq!(send_on(&connection, &TIMER).expect("delivered"), 1);
        assert_eq!(
            received.lock().expect("lock").as_slice(),
            [(
                "Spellbar".to_owned(),
                "Tea".to_owned(),
                "5 min is up.".to_owned(),
                Some("alarm-clock-elapsed".to_owned())
            )]
        );

        // The server quits: notifications have nowhere to go again.
        drop(server);
        let gone = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !has_server(&connection).expect("the bus answers")
        });
        assert!(gone, "the bus still reports a notification server");
        assert!(send_on(&connection, &TIMER).is_err());
    }
}
