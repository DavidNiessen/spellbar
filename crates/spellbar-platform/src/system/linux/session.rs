//! Screen locking, power and session control over D-Bus.
//!
//! Power and session actions go through systemd-logind (or elogind, which implements the same
//! interface). Restart, shut down and log out prefer the desktop's own session manager when
//! one is running: it asks applications to save their work and lets them cancel, where logind
//! alone would end their processes. Session managers are asked for the variant without a
//! confirmation dialog, since Spellbar asks for confirmation itself.
//!
//! Locking prefers the desktop's screen saver service, whose `Lock` call fails if nothing can
//! lock; logind's `Session.Lock` only broadcasts a request and succeeds even when no screen
//! locker listens.

use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::{Error, Result};

/// Timeout for availability probes, which must not hold up the command list.
pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Timeout for actions, which may wait for the user to authenticate.
const ACTION_TIMEOUT: Duration = Duration::from_mins(5);

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
const LOGIND_SESSION: &str = "org.freedesktop.login1.Session";
const LOGIND_USER: &str = "org.freedesktop.login1.User";

/// Screen saver services that lock on request: (bus name, object path, interface).
const SCREEN_SAVERS: &[(&str, &str, &str)] = &[
    (
        "org.gnome.ScreenSaver",
        "/org/gnome/ScreenSaver",
        "org.gnome.ScreenSaver",
    ),
    (
        "org.freedesktop.ScreenSaver",
        "/ScreenSaver",
        "org.freedesktop.ScreenSaver",
    ),
];

/// Opens a connection to the system or session bus.
pub(super) fn connect(system: bool, timeout: Duration) -> zbus::Result<Connection> {
    let builder = if system {
        Builder::system()?
    } else {
        Builder::session()?
    };
    builder.method_timeout(timeout).build()
}

/// Whether a service currently owns `name` on the bus.
pub(super) fn has_owner(conn: &Connection, name: &str) -> bool {
    let check = || -> zbus::Result<bool> {
        let proxy = zbus::blocking::fdo::DBusProxy::new(conn)?;
        Ok(proxy.name_has_owner(name.try_into()?)?)
    };
    check().unwrap_or_else(|err| {
        log::debug!("cannot ask the bus about {name}: {err}");
        false
    })
}

/// Whether `name` is running or can be started on demand.
pub(super) fn is_reachable(conn: &Connection, name: &str) -> bool {
    has_owner(conn, name) || {
        let activatable = || -> zbus::Result<bool> {
            let proxy = zbus::blocking::fdo::DBusProxy::new(conn)?;
            Ok(proxy
                .list_activatable_names()?
                .iter()
                .any(|n| n.as_str() == name))
        };
        activatable().unwrap_or(false)
    }
}

/// Reads a D-Bus property.
pub(super) fn property<T>(
    conn: &Connection,
    destination: &str,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    let reply = conn.call_method(
        Some(destination),
        path,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(interface, name),
    )?;
    let value: OwnedValue = reply.body().deserialize()?;
    T::try_from(value).map_err(Into::into)
}

/// The answer of logind's `Can*` methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ability {
    /// Allowed without authentication.
    Yes,
    /// Allowed after authenticating.
    Challenge,
    /// Not allowed.
    No,
    /// Not supported by the hardware or configuration.
    NotApplicable,
}

impl Ability {
    pub(super) fn parse(answer: &str) -> Self {
        match answer {
            "yes" => Self::Yes,
            "challenge" => Self::Challenge,
            "na" => Self::NotApplicable,
            _ => Self::No,
        }
    }

    pub(super) fn is_usable(self) -> bool {
        matches!(self, Self::Yes | Self::Challenge)
    }
}

/// What logind allows for the current user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Logind {
    pub suspend: Ability,
    pub reboot: Ability,
    pub power_off: Ability,
    /// Whether the user's graphical session was found.
    pub session: bool,
}

impl Logind {
    /// Asks logind; `None` if it is not reachable.
    pub(super) fn probe(conn: &Connection) -> Option<Self> {
        let ask = |method: &str| -> zbus::Result<Ability> {
            let reply =
                conn.call_method(Some(LOGIND), LOGIND_PATH, Some(LOGIND_MANAGER), method, &())?;
            Ok(Ability::parse(&reply.body().deserialize::<String>()?))
        };
        let suspend = match ask("CanSuspend") {
            Ok(ability) => ability,
            Err(err) => {
                log::debug!("logind is not available: {err}");
                return None;
            }
        };
        let ask = |method| {
            ask(method).unwrap_or_else(|err| {
                log::debug!("logind {method} failed: {err}");
                Ability::No
            })
        };
        Some(Self {
            suspend,
            reboot: ask("CanReboot"),
            power_off: ask("CanPowerOff"),
            session: session_path(conn).is_ok(),
        })
    }
}

/// Finds the logind session to lock or end.
///
/// `XDG_SESSION_ID` and the session of Spellbar's own process are tried first. Applications
/// started by the user's service manager belong to no session, so the user's display session
/// (the graphical one) is the fallback.
fn session_path(conn: &Connection) -> zbus::Result<OwnedObjectPath> {
    if let Some(id) = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|id| !id.is_empty())
    {
        match call_manager::<_, OwnedObjectPath>(conn, "GetSession", &(id.as_str(),)) {
            Ok(path) => return Ok(path),
            Err(err) => log::debug!("logind has no session {id}: {err}"),
        }
    }
    if let Ok(path) = call_manager(conn, "GetSessionByPID", &(std::process::id(),)) {
        return Ok(path);
    }
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let user: OwnedObjectPath = call_manager(conn, "GetUser", &(uid,))?;
    let (_, display): (String, OwnedObjectPath) =
        property(conn, LOGIND, user.as_str(), LOGIND_USER, "Display")?;
    if display.as_str() == "/" {
        return Err(zbus::Error::Failure(
            "the user has no graphical session".into(),
        ));
    }
    Ok(display)
}

/// Calls a method of the logind manager and returns its single result.
fn call_manager<B, T>(conn: &Connection, method: &str, body: &B) -> zbus::Result<T>
where
    B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    T: for<'de> zbus::zvariant::DynamicDeserialize<'de>,
{
    let reply = conn.call_method(
        Some(LOGIND),
        LOGIND_PATH,
        Some(LOGIND_MANAGER),
        method,
        body,
    )?;
    reply.body().deserialize()
}

/// Whether a screen saver service that can lock is running.
pub(super) fn has_screen_saver(session: &Connection) -> bool {
    SCREEN_SAVERS
        .iter()
        .any(|(name, _, _)| has_owner(session, name))
}

pub(super) fn lock_screen() -> Result<()> {
    match connect(false, ACTION_TIMEOUT) {
        Ok(session) => {
            for &(name, path, interface) in SCREEN_SAVERS {
                if !has_owner(&session, name) {
                    continue;
                }
                match session.call_method(Some(name), path, Some(interface), "Lock", &()) {
                    Ok(_) => return Ok(()),
                    Err(err) => log::debug!("{name} could not lock the screen: {err}"),
                }
            }
        }
        Err(err) => log::debug!("no session bus, locking through logind: {err}"),
    }
    let system = connect(true, ACTION_TIMEOUT).map_err(|err| Error::os("logind", err))?;
    let session = session_path(&system).map_err(|err| Error::os("logind", err))?;
    system
        .call_method(
            Some(LOGIND),
            session.as_str(),
            Some(LOGIND_SESSION),
            "Lock",
            &(),
        )
        .map_err(|err| Error::os("logind Session.Lock", err))?;
    Ok(())
}

pub(super) fn suspend() -> Result<()> {
    let system = connect(true, ACTION_TIMEOUT).map_err(|err| Error::os("logind", err))?;
    // `interactive` lets polkit ask for a password where the policy requires one.
    system
        .call_method(
            Some(LOGIND),
            LOGIND_PATH,
            Some(LOGIND_MANAGER),
            "Suspend",
            &(true,),
        )
        .map_err(|err| Error::os("logind Suspend", err))?;
    Ok(())
}

/// How to end the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndSession {
    LogOut,
    Restart,
    PowerOff,
}

/// Desktop session managers, in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionManager {
    /// KDE Plasma 5.25 and later.
    PlasmaShutdown,
    /// Older KDE Plasma.
    Ksmserver,
    /// GNOME, and desktops that reuse its interface (Cinnamon, MATE, Budgie).
    Gnome,
    /// Xfce.
    Xfce,
}

impl SessionManager {
    pub(super) const ALL: [Self; 4] = [
        Self::PlasmaShutdown,
        Self::Ksmserver,
        Self::Gnome,
        Self::Xfce,
    ];

    pub(super) fn bus_name(self) -> &'static str {
        match self {
            Self::PlasmaShutdown => "org.kde.Shutdown",
            Self::Ksmserver => "org.kde.ksmserver",
            Self::Gnome => "org.gnome.SessionManager",
            Self::Xfce => "org.xfce.SessionManager",
        }
    }

    fn call(self, conn: &Connection, kind: EndSession) -> zbus::Result<()> {
        let name = self.bus_name();
        match self {
            Self::PlasmaShutdown => {
                let method = match kind {
                    EndSession::LogOut => "logout",
                    EndSession::Restart => "logoutAndReboot",
                    EndSession::PowerOff => "logoutAndShutdown",
                };
                conn.call_method(Some(name), "/Shutdown", Some(name), method, &())?;
            }
            Self::Ksmserver => {
                // logout(confirm, type, mode): no confirmation; none (log out only), reboot or
                // halt; the default mode.
                let kind: i32 = match kind {
                    EndSession::LogOut => 0,
                    EndSession::Restart => 1,
                    EndSession::PowerOff => 2,
                };
                conn.call_method(
                    Some(name),
                    "/KSMServer",
                    Some("org.kde.KSMServerInterface"),
                    "logout",
                    &(0i32, kind, -1i32),
                )?;
            }
            Self::Gnome => {
                let path = "/org/gnome/SessionManager";
                match kind {
                    // Mode 1: log out without a confirmation dialog.
                    EndSession::LogOut => {
                        conn.call_method(Some(name), path, Some(name), "Logout", &(1u32,))?
                    }
                    EndSession::Restart => {
                        conn.call_method(Some(name), path, Some(name), "RequestReboot", &())?
                    }
                    EndSession::PowerOff => {
                        conn.call_method(Some(name), path, Some(name), "RequestShutdown", &())?
                    }
                };
            }
            Self::Xfce => {
                let path = "/org/xfce/SessionManager";
                // `allow_save` lets applications save their state; no dialog is shown.
                match kind {
                    EndSession::LogOut => {
                        conn.call_method(Some(name), path, Some(name), "Logout", &(false, true))?
                    }
                    EndSession::Restart => {
                        conn.call_method(Some(name), path, Some(name), "Restart", &(true,))?
                    }
                    EndSession::PowerOff => {
                        conn.call_method(Some(name), path, Some(name), "Shutdown", &(true,))?
                    }
                };
            }
        }
        Ok(())
    }
}

/// The session managers running on the session bus.
pub(super) fn running_session_managers(session: &Connection) -> Vec<SessionManager> {
    SessionManager::ALL
        .into_iter()
        .filter(|manager| has_owner(session, manager.bus_name()))
        .collect()
}

pub(super) fn end_session(kind: EndSession) -> Result<()> {
    match connect(false, ACTION_TIMEOUT) {
        Ok(session) => {
            for manager in running_session_managers(&session) {
                match manager.call(&session, kind) {
                    Ok(()) => return Ok(()),
                    Err(err) => log::warn!("{} refused {kind:?}: {err}", manager.bus_name()),
                }
            }
        }
        Err(err) => log::debug!("no session bus, using logind: {err}"),
    }

    let system = connect(true, ACTION_TIMEOUT).map_err(|err| Error::os("logind", err))?;
    let result = match kind {
        EndSession::LogOut => {
            let session = session_path(&system).map_err(|err| Error::os("logind", err))?;
            system.call_method(
                Some(LOGIND),
                session.as_str(),
                Some(LOGIND_SESSION),
                "Terminate",
                &(),
            )
        }
        EndSession::Restart => system.call_method(
            Some(LOGIND),
            LOGIND_PATH,
            Some(LOGIND_MANAGER),
            "Reboot",
            &(true,),
        ),
        EndSession::PowerOff => system.call_method(
            Some(LOGIND),
            LOGIND_PATH,
            Some(LOGIND_MANAGER),
            "PowerOff",
            &(true,),
        ),
    };
    result
        .map(drop)
        .map_err(|err| Error::os("logind", format!("{kind:?}: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_logind_answers() {
        assert_eq!(Ability::parse("yes"), Ability::Yes);
        assert_eq!(Ability::parse("challenge"), Ability::Challenge);
        assert_eq!(Ability::parse("na"), Ability::NotApplicable);
        assert_eq!(Ability::parse("no"), Ability::No);
        assert_eq!(Ability::parse("something new"), Ability::No);
        assert!(Ability::Yes.is_usable() && Ability::Challenge.is_usable());
        assert!(!Ability::No.is_usable() && !Ability::NotApplicable.is_usable());
    }

    #[test]
    fn session_managers_have_distinct_names() {
        let mut names: Vec<_> = SessionManager::ALL.iter().map(|m| m.bus_name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SessionManager::ALL.len());
    }
}
