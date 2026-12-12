//! Linux: X11 windows through the window manager's EWMH hints. Without a window manager,
//! windows are configured directly. Wayland gives clients no access to other windows.

use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::ErrorKind;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
    StackMode, Window,
};
use x11rb::rust_connection::RustConnection;

use super::geometry::{Strut, work_area_with_struts};
use super::{Display, Rect, WindowApp, WindowId, WindowInfo, WindowState};
use crate::clipboard::{front_window as active_or_focus, is_wayland, parse_wm_class};
use crate::{Error, Result};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLOSE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_DESKTOP_NAMES,
        _NET_FRAME_EXTENTS,
        _NET_MOVERESIZE_WINDOW,
        _NET_SHOWING_DESKTOP,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WORKAREA,
        UTF8_STRING,
        WM_CHANGE_STATE,
        WM_STATE,
    }
}

/// `_NET_WM_DESKTOP` of a window shown on every desktop.
const ALL_DESKTOPS: u32 = 0xFFFF_FFFF;
/// Source indication of client messages: a pager or similar tool acting for the user, which
/// window managers obey without their focus stealing prevention.
const SOURCE_PAGER: u32 = 2;
/// `_NET_WM_STATE` actions.
const STATE_REMOVE: u32 = 0;
const STATE_TOGGLE: u32 = 2;
/// `WM_CHANGE_STATE` to `IconicState`, which asks the window manager to minimize.
const ICONIC_STATE: u32 = 3;
/// `_NET_MOVERESIZE_WINDOW` flags: north west gravity (the frame's top left corner goes to
/// x, y), and which of x, y, width and height are given.
const MOVERESIZE_NORTH_WEST_ALL: u32 = 1 | (0b1111 << 8);
/// How long the window manager gets to take a window out of the maximized or full screen
/// state before it is moved, so it does not restore the old size over the new frame.
const UNMAXIMIZE_SETTLE: Duration = Duration::from_millis(50);
/// The longest property this reads, in 32-bit units: enough for a long title or a client list
/// of thousands of windows.
const PROPERTY_LENGTH: u32 = 64 * 1024;

struct X11 {
    conn: RustConnection,
    root: Window,
    root_width: i32,
    root_height: i32,
    atoms: Atoms,
}

fn connect() -> Result<X11> {
    if is_wayland() {
        return Err(Error::unsupported(
            "Wayland does not let applications manage the windows of others",
        ));
    }
    let (conn, screen) = x11rb::connect(None)
        .map_err(|err| Error::unsupported(format!("managing windows needs an X display: {err}")))?;
    let setup_screen = conn
        .setup()
        .roots
        .get(screen)
        .ok_or_else(|| x11("find the screen", "no such screen"))?;
    let (root, root_width, root_height) = (
        setup_screen.root,
        i32::from(setup_screen.width_in_pixels),
        i32::from(setup_screen.height_in_pixels),
    );
    let atoms = Atoms::new(&conn)
        .map_err(|err| x11("intern atoms", err))?
        .reply()
        .map_err(|err| x11("intern atoms", err))?;
    Ok(X11 {
        conn,
        root,
        root_width,
        root_height,
        atoms,
    })
}

pub(super) fn front_window() -> Result<Option<WindowId>> {
    let x = connect()?;
    let Some(window) = active_or_focus(&x.conn, x.root, x.atoms._NET_ACTIVE_WINDOW) else {
        return Ok(None);
    };
    if x.pid(window) == Some(std::process::id()) {
        return Ok(None);
    }
    Ok(Some(WindowId::from_raw(u64::from(window))))
}

pub(super) fn windows() -> Result<Vec<WindowInfo>> {
    let x = connect()?;
    let current_desktop = x.cardinal(x.root, x.atoms._NET_CURRENT_DESKTOP);
    let desktop_names = x.desktop_names();
    let own_pid = std::process::id();
    let mut windows = Vec::new();
    // Stacking order runs from the bottom to the top: the top window was used last.
    for window in x.client_list().into_iter().rev() {
        let Some(info) = x.info(window) else {
            // Closed while listing.
            continue;
        };
        if info.app.pid == Some(own_pid) || !x.is_switchable(window) {
            continue;
        }
        let other_desktop = x
            .cardinal(window, x.atoms._NET_WM_DESKTOP)
            .filter(|&desktop| desktop != ALL_DESKTOPS && Some(desktop) != current_desktop)
            .map(|desktop| desktop_name(&desktop_names, desktop));
        // Window managers mark the windows of other desktops hidden too, so whether those
        // are minimized cannot be told.
        windows.push(WindowInfo {
            minimized: info.minimized && other_desktop.is_none(),
            other_desktop,
            ..info
        });
    }
    Ok(windows)
}

/// The name of a desktop, or "Desktop N" (counted from 1) without one.
fn desktop_name(names: &[String], desktop: u32) -> String {
    usize::try_from(desktop)
        .ok()
        .and_then(|index| names.get(index))
        .filter(|name| !name.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Desktop {}", u64::from(desktop) + 1))
}

pub(super) fn state(window: WindowId) -> Result<WindowState> {
    let x = connect()?;
    x.state(client(window)?)
}

pub(super) fn set_frame(window: WindowId, frame: Rect) -> Result<()> {
    let x = connect()?;
    let window = client(window)?;
    let state = x.state(window)?;
    if x.has_window_manager() {
        if state.maximized || state.fullscreen {
            x.change_state(
                window,
                STATE_REMOVE,
                x.atoms._NET_WM_STATE_MAXIMIZED_VERT,
                x.atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            )?;
            x.change_state(window, STATE_REMOVE, x.atoms._NET_WM_STATE_FULLSCREEN, 0)?;
            x.flush()?;
            std::thread::sleep(UNMAXIMIZE_SETTLE);
        }
        let (left, right, top, bottom) = x.frame_extents(window);
        let width = u32::try_from(frame.width - left - right)
            .unwrap_or(1)
            .max(1);
        let height = u32::try_from(frame.height - top - bottom)
            .unwrap_or(1)
            .max(1);
        #[allow(
            clippy::cast_sign_loss,
            reason = "client messages carry signed coordinates in unsigned fields"
        )]
        let data = [
            MOVERESIZE_NORTH_WEST_ALL | (SOURCE_PAGER << 12),
            frame.x as u32,
            frame.y as u32,
            width,
            height,
        ];
        x.send_to_root(window, x.atoms._NET_MOVERESIZE_WINDOW, data)?;
    } else {
        let width = u32::try_from(frame.width).unwrap_or(1).max(1);
        let height = u32::try_from(frame.height).unwrap_or(1).max(1);
        x.conn
            .configure_window(
                window,
                &ConfigureWindowAux::new()
                    .x(frame.x)
                    .y(frame.y)
                    .width(width)
                    .height(height),
            )
            .map_err(|err| x11("configure the window", err))?;
    }
    x.flush()
}

pub(super) fn displays() -> Result<Vec<Display>> {
    let x = connect()?;
    let root = Rect::new(0, 0, x.root_width, x.root_height);
    let mut monitors: Vec<(bool, Rect)> = x
        .conn
        .randr_get_monitors(x.root, true)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| {
            reply
                .monitors
                .iter()
                .map(|monitor| {
                    (
                        monitor.primary,
                        Rect::new(
                            i32::from(monitor.x),
                            i32::from(monitor.y),
                            i32::from(monitor.width),
                            i32::from(monitor.height),
                        ),
                    )
                })
                .filter(|(_, rect)| !rect.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if monitors.is_empty() {
        monitors.push((true, root));
    }
    // The primary monitor first; the sort is stable.
    monitors.sort_by_key(|(primary, _)| !primary);
    let struts: Vec<Strut> = x
        .client_list()
        .into_iter()
        .filter_map(|window| x.strut(window))
        .collect();
    let wm_area = x.workarea();
    let single = monitors.len() == 1;
    Ok(monitors
        .into_iter()
        .map(|(_, frame)| {
            let mut work_area = work_area_with_struts(frame, x.root_width, x.root_height, &struts);
            // With one monitor the window manager's own work area is exact; with several it
            // is only their common bounding box.
            if single && let Some(area) = wm_area.and_then(|area| area.intersection(&work_area)) {
                work_area = area;
            }
            Display { frame, work_area }
        })
        .collect())
}

pub(super) fn minimize(window: WindowId) -> Result<()> {
    let x = connect()?;
    let window = client(window)?;
    x.state(window)?;
    x.send_to_root(window, x.atoms.WM_CHANGE_STATE, [ICONIC_STATE, 0, 0, 0, 0])?;
    x.flush()
}

pub(super) fn toggle_fullscreen(window: WindowId) -> Result<()> {
    let x = connect()?;
    let window = client(window)?;
    x.state(window)?;
    if !x.has_window_manager() {
        return Err(Error::unsupported(
            "full screen mode needs a window manager",
        ));
    }
    x.change_state(window, STATE_TOGGLE, x.atoms._NET_WM_STATE_FULLSCREEN, 0)?;
    x.flush()
}

pub(super) fn close(window: WindowId) -> Result<()> {
    let x = connect()?;
    x.close(client(window)?)?;
    x.flush()
}

/// Whether the window manager can show the desktop (`_NET_SHOWING_DESKTOP`).
pub(crate) fn can_show_desktop() -> bool {
    connect().is_ok_and(|x| {
        x.has_window_manager()
            && x.atoms_of(x.root, x.atoms._NET_SUPPORTED)
                .contains(&x.atoms._NET_SHOWING_DESKTOP)
    })
}

/// Shows the desktop, or brings the windows back when it is showing. Returns whether the
/// desktop shows now.
pub(crate) fn toggle_showing_desktop() -> Result<bool> {
    let x = connect()?;
    if !x.has_window_manager() {
        return Err(Error::unsupported(
            "showing the desktop needs a window manager",
        ));
    }
    let showing = x
        .cardinal(x.root, x.atoms._NET_SHOWING_DESKTOP)
        .is_some_and(|value| value != 0);
    x.send_to_root(
        x.root,
        x.atoms._NET_SHOWING_DESKTOP,
        [u32::from(!showing), 0, 0, 0, 0],
    )?;
    x.flush()?;
    Ok(!showing)
}

pub(super) fn focus(window: WindowId) -> Result<()> {
    let x = connect()?;
    let window = client(window)?;
    x.state(window)?;
    if x.has_window_manager() {
        if let Some(desktop) = x.cardinal(window, x.atoms._NET_WM_DESKTOP)
            && desktop != ALL_DESKTOPS
            && x.cardinal(x.root, x.atoms._NET_CURRENT_DESKTOP) != Some(desktop)
        {
            x.send_to_root(x.root, x.atoms._NET_CURRENT_DESKTOP, [desktop, 0, 0, 0, 0])?;
        }
        let active = x
            .window_property(x.root, x.atoms._NET_ACTIVE_WINDOW)
            .unwrap_or(x11rb::NONE);
        x.send_to_root(
            window,
            x.atoms._NET_ACTIVE_WINDOW,
            [SOURCE_PAGER, x11rb::CURRENT_TIME, active, 0, 0],
        )?;
    } else {
        x.conn
            .map_window(window)
            .and_then(|_| {
                x.conn.configure_window(
                    window,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )
            })
            .and_then(|_| {
                x.conn.set_input_focus(
                    x11rb::protocol::xproto::InputFocus::PARENT,
                    window,
                    x11rb::CURRENT_TIME,
                )
            })
            .map_err(|err| x11("focus the window", err))?;
    }
    x.flush()
}

pub(super) fn quit_app(window: WindowId) -> Result<()> {
    let x = connect()?;
    let window = client(window)?;
    let Some(pid) = x.pid(window) else {
        // Without a process ID the application's other windows are unknown.
        x.close(window)?;
        return x.flush();
    };
    for other in x.client_list() {
        if x.pid(other) == Some(pid) {
            x.close(other)?;
        }
    }
    x.flush()
}

/// The X window of an identifier.
fn client(window: WindowId) -> Result<Window> {
    Window::try_from(window.raw()).map_err(|_| Error::WindowNotFound)
}

impl X11 {
    fn flush(&self) -> Result<()> {
        self.conn
            .flush()
            .map_err(|err| x11("send the request", err))?;
        // A round trip: the server has processed every request when it answers.
        self.conn
            .get_input_focus()
            .map_err(|err| x11("send the request", err))?
            .reply()
            .map(drop)
            .map_err(|err| x11("send the request", err))
    }

    fn has_window_manager(&self) -> bool {
        self.window_property(self.root, self.atoms._NET_SUPPORTING_WM_CHECK)
            .is_some()
    }

    /// The managed windows, from the bottom of the stack to the top where the window manager
    /// tells the stacking order.
    fn client_list(&self) -> Vec<Window> {
        [
            self.atoms._NET_CLIENT_LIST_STACKING,
            self.atoms._NET_CLIENT_LIST,
        ]
        .into_iter()
        .find_map(|atom| {
            let windows = self.cardinals(self.root, atom, AtomEnum::WINDOW.into())?;
            (!windows.is_empty()).then_some(windows)
        })
        .unwrap_or_default()
    }

    fn property(
        &self,
        window: Window,
        property: Atom,
        kind: Atom,
    ) -> Result<x11rb::protocol::xproto::GetPropertyReply> {
        self.conn
            .get_property(false, window, property, kind, 0, PROPERTY_LENGTH)
            .map_err(|err| x11("read a property", err))?
            .reply()
            .map_err(reply_error)
    }

    fn cardinals(&self, window: Window, property: Atom, kind: Atom) -> Option<Vec<u32>> {
        let reply = self.property(window, property, kind).ok()?;
        Some(reply.value32()?.collect())
    }

    fn cardinal(&self, window: Window, property: Atom) -> Option<u32> {
        self.cardinals(window, property, AtomEnum::CARDINAL.into())?
            .first()
            .copied()
    }

    fn window_property(&self, window: Window, property: Atom) -> Option<Window> {
        self.cardinals(window, property, AtomEnum::WINDOW.into())?
            .first()
            .copied()
            .filter(|&window| window != x11rb::NONE)
    }

    fn atoms_of(&self, window: Window, property: Atom) -> Vec<Atom> {
        self.cardinals(window, property, AtomEnum::ATOM.into())
            .unwrap_or_default()
    }

    fn pid(&self, window: Window) -> Option<u32> {
        self.cardinal(window, self.atoms._NET_WM_PID)
            .filter(|&pid| pid != 0)
    }

    fn text(&self, window: Window, property: Atom, kind: Atom) -> Option<String> {
        let reply = self.property(window, property, kind).ok()?;
        (reply.format == 8 && !reply.value.is_empty())
            .then(|| String::from_utf8_lossy(&reply.value).into_owned())
    }

    fn title(&self, window: Window) -> String {
        self.text(window, self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING)
            .or_else(|| {
                // `WM_NAME` may be Latin-1 or compound text; most applications set
                // `_NET_WM_NAME` too.
                let reply = self
                    .property(window, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into())
                    .ok()?;
                (reply.format == 8).then(|| latin1_or_utf8(&reply.value))
            })
            .unwrap_or_default()
    }

    fn desktop_names(&self) -> Vec<String> {
        self.text(
            self.root,
            self.atoms._NET_DESKTOP_NAMES,
            self.atoms.UTF8_STRING,
        )
        .map(|names| {
            names
                .split('\0')
                .map(str::to_owned)
                .collect::<Vec<String>>()
        })
        .unwrap_or_default()
    }

    /// What the switcher shows of a window; `None` when it is gone.
    fn info(&self, window: Window) -> Option<WindowInfo> {
        let state = self.state(window).ok()?;
        let class = self
            .property(window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())
            .ok()
            .and_then(|reply| parse_wm_class(&reply.value));
        let pid = self.pid(window);
        let path = pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok());
        let (instance, class) = class.unwrap_or_default();
        let id = if class.is_empty() {
            instance.clone()
        } else {
            class
        };
        let name = if id.is_empty() {
            path.as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            id.clone()
        };
        Some(WindowInfo {
            id: WindowId::from_raw(u64::from(window)),
            title: self.title(window),
            app: WindowApp {
                name,
                id,
                instance: (!instance.is_empty()).then_some(instance),
                pid,
                path,
            },
            minimized: state.minimized,
            other_desktop: None,
        })
    }

    /// Whether a window belongs in the switcher: a normal window (or one without a type)
    /// that does not ask to stay out of the task bar.
    fn is_switchable(&self, window: Window) -> bool {
        let types = self.atoms_of(window, self.atoms._NET_WM_WINDOW_TYPE);
        let normal = types.is_empty()
            || types.iter().any(|&kind| {
                kind == self.atoms._NET_WM_WINDOW_TYPE_NORMAL
                    || kind == self.atoms._NET_WM_WINDOW_TYPE_DIALOG
            });
        normal
            && !self
                .atoms_of(window, self.atoms._NET_WM_STATE)
                .contains(&self.atoms._NET_WM_STATE_SKIP_TASKBAR)
    }

    /// `_NET_FRAME_EXTENTS`: the decorations the window manager adds on the left, right, top
    /// and bottom.
    fn frame_extents(&self, window: Window) -> (i32, i32, i32, i32) {
        let extents = self
            .cardinals(
                window,
                self.atoms._NET_FRAME_EXTENTS,
                AtomEnum::CARDINAL.into(),
            )
            .unwrap_or_default();
        let at = |index: usize| {
            extents
                .get(index)
                .and_then(|&value| i32::try_from(value).ok())
                .unwrap_or(0)
        };
        (at(0), at(1), at(2), at(3))
    }

    fn state(&self, window: Window) -> Result<WindowState> {
        let geometry = self
            .conn
            .get_geometry(window)
            .map_err(|err| x11("read the window geometry", err))?
            .reply()
            .map_err(reply_error)?;
        let origin = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .map_err(|err| x11("read the window position", err))?
            .reply()
            .map_err(reply_error)?;
        let (left, right, top, bottom) = self.frame_extents(window);
        let frame = Rect::new(
            i32::from(origin.dst_x) - left,
            i32::from(origin.dst_y) - top,
            i32::from(geometry.width) + left + right,
            i32::from(geometry.height) + top + bottom,
        );
        let states = self.atoms_of(window, self.atoms._NET_WM_STATE);
        let has = |atom: Atom| states.contains(&atom);
        let iconic = self
            .cardinals(window, self.atoms.WM_STATE, self.atoms.WM_STATE)
            .and_then(|values| values.first().copied())
            == Some(ICONIC_STATE);
        Ok(WindowState {
            frame,
            maximized: has(self.atoms._NET_WM_STATE_MAXIMIZED_VERT)
                && has(self.atoms._NET_WM_STATE_MAXIMIZED_HORZ),
            fullscreen: has(self.atoms._NET_WM_STATE_FULLSCREEN),
            minimized: has(self.atoms._NET_WM_STATE_HIDDEN) || iconic,
        })
    }

    fn strut(&self, window: Window) -> Option<Strut> {
        [self.atoms._NET_WM_STRUT_PARTIAL, self.atoms._NET_WM_STRUT]
            .into_iter()
            .find_map(|atom| {
                let values = self.cardinals(window, atom, AtomEnum::CARDINAL.into())?;
                Strut::from_values(&values, self.root_width, self.root_height)
            })
    }

    /// The window manager's work area on the current desktop.
    fn workarea(&self) -> Option<Rect> {
        let values = self.cardinals(
            self.root,
            self.atoms._NET_WORKAREA,
            AtomEnum::CARDINAL.into(),
        )?;
        let desktop = self
            .cardinal(self.root, self.atoms._NET_CURRENT_DESKTOP)
            .and_then(|desktop| usize::try_from(desktop).ok())
            .unwrap_or(0);
        let area = values
            .chunks_exact(4)
            .nth(desktop)
            .or_else(|| values.chunks_exact(4).next())?;
        let value = |index: usize| i32::try_from(area[index]).ok();
        let rect = Rect::new(value(0)?, value(1)?, value(2)?, value(3)?);
        (!rect.is_empty()).then_some(rect)
    }

    /// Sends a `_NET_WM_STATE` change for up to two states.
    fn change_state(&self, window: Window, action: u32, first: Atom, second: Atom) -> Result<()> {
        self.send_to_root(
            window,
            self.atoms._NET_WM_STATE,
            [action, first, second, SOURCE_PAGER, 0],
        )
    }

    fn close(&self, window: Window) -> Result<()> {
        if self.has_window_manager() {
            self.send_to_root(
                window,
                self.atoms._NET_CLOSE_WINDOW,
                [x11rb::CURRENT_TIME, SOURCE_PAGER, 0, 0, 0],
            )
        } else {
            self.conn
                .destroy_window(window)
                .map(drop)
                .map_err(|err| x11("close the window", err))
        }
    }

    /// Sends a client message about `window` to the root window, where the window manager
    /// listens for requests.
    fn send_to_root(&self, window: Window, kind: Atom, data: [u32; 5]) -> Result<()> {
        let event = ClientMessageEvent::new(32, window, kind, data);
        self.conn
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .map(drop)
            .map_err(|err| x11("send a request to the window manager", err))
    }
}

/// A `WM_NAME`: UTF-8 when it is valid UTF-8 (many applications write it so), Latin-1
/// otherwise, as the property's type `STRING` says.
fn latin1_or_utf8(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

/// A failed request: a window that is gone, or another error.
fn reply_error(err: ReplyError) -> Error {
    match &err {
        ReplyError::X11Error(error)
            if matches!(error.error_kind, ErrorKind::Window | ErrorKind::Drawable) =>
        {
            Error::WindowNotFound
        }
        _ => x11("read the window", err),
    }
}

fn x11(what: &str, err: impl std::fmt::Display) -> Error {
    Error::Os {
        api: "X11",
        message: format!("{what}: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_without_names_are_counted_from_one() {
        let names = vec!["Main".to_owned(), String::new()];
        assert_eq!(desktop_name(&names, 0), "Main");
        assert_eq!(desktop_name(&names, 1), "Desktop 2");
        assert_eq!(desktop_name(&names, 6), "Desktop 7");
    }

    #[test]
    fn wm_name_is_utf8_or_latin1() {
        assert_eq!(latin1_or_utf8("Grüße".as_bytes()), "Grüße");
        assert_eq!(latin1_or_utf8(b"Gr\xfc\xdfe"), "Grüße");
    }
}
