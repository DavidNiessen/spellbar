//! Windows: low-level keyboard and mouse hooks on a thread with a message loop, and
//! `SendInput` with this crate's marker in `dwExtraInfo`.
//!
//! The hook translates keys with `ToUnicodeEx` in the mode that leaves the system's keyboard
//! state alone (flag 4, Windows 10 1607 and later). Translating the usual way would consume
//! a pending dead key before the application sees it, breaking accents for the user. The
//! price is that the hook combines dead keys itself, see [`super::dead_key`]. Keyboard state
//! (Shift, Control, Alt, Caps Lock) is tracked from the hook's own events, because the hook
//! thread's key state does not follow input meant for other threads.

use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
    ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_C, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_INSERT,
    VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_PACKET,
    VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_TAB, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ES_PASSWORD, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow,
    GetGUIThreadInfo, GetMessageW, GetWindowLongW, GetWindowThreadProcessId, HC_ACTION, HHOOK,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
};

use super::shortcuts::{Key as ChordKey, Keys, Modifier};
use super::{Chord, Key, KeyEvent, Modifiers, PasteKey, ResetCause, classify, dead_key, pc_chord};
use crate::{Error, Result};

mod hyper;

pub(super) use hyper::Hyper;

/// The `dwExtraInfo` of input this crate sends.
const OWN_EVENT: usize = 0x474c_494e;

/// `ToUnicodeEx` flag: do not change the keyboard state.
const KEEP_KEYBOARD_STATE: u32 = 0x4;

thread_local! {
    /// The hook thread's state. Hook procedures get no context pointer, and they run on the
    /// thread that installed them.
    static HOOK: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// Runs the hooks on their own thread until dropped.
pub(super) struct Monitor {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub(super) fn start(events: Sender<KeyEvent>) -> Result<Self> {
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("key-monitor".into())
            .spawn(move || run_hooks(events, &ready))
            .map_err(|err| Error::os("start the key monitor", err))?;
        match started.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(Error::os("start the key monitor", "the hook thread ended"))
            }
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: posts a message without pointers to the hook thread, whose queue exists.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Err(err) = posted {
            log::warn!("could not stop the key monitor: {err}");
            return;
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("the key monitor panicked");
        }
    }
}

/// Installs the hooks, reports the thread id through `ready` and pumps messages, which is
/// when the system calls the hooks, until `WM_QUIT`.
fn run_hooks(events: Sender<KeyEvent>, ready: &Sender<Result<u32>>) {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid MSG. Peeking creates the thread's message queue, so that
    // the quit message posted by `Drop` cannot get lost.
    unsafe {
        let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE);
    }
    HOOK.set(Some(HookState::new(events)));
    // SAFETY: the hook procedures match HOOKPROC and live in this module; the module handle
    // of the executable stays valid for the life of the process.
    let hooks = unsafe {
        let module = GetModuleHandleW(None).ok().map(HINSTANCE::from);
        (
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), module, 0),
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0),
        )
    };
    let (keyboard, mouse) = match hooks {
        (Ok(keyboard), Ok(mouse)) => (keyboard, mouse),
        (keyboard, mouse) => {
            let err = keyboard.as_ref().err().or(mouse.as_ref().err()).cloned();
            unhook([keyboard.ok(), mouse.ok()]);
            HOOK.set(None);
            let message = err.map_or_else(String::new, |err| err.to_string());
            let _ = ready.send(Err(Error::os("SetWindowsHookExW", message)));
            return;
        }
    };
    // SAFETY: takes no arguments.
    let thread_id = unsafe { GetCurrentThreadId() };
    if ready.send(Ok(thread_id)).is_ok() {
        // SAFETY: `message` is a valid MSG; GetMessageW returns 0 for WM_QUIT and -1 on
        // errors, both of which end the loop. The thread has no windows to dispatch to.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {}
    }
    unhook([Some(keyboard), Some(mouse)]);
    HOOK.set(None);
}

fn unhook(hooks: [Option<HHOOK>; 2]) {
    for hook in hooks.into_iter().flatten() {
        // SAFETY: the hook was installed by this thread and is removed once.
        if let Err(err) = unsafe { UnhookWindowsHookEx(hook) } {
            log::warn!("could not remove a key monitor hook: {err}");
        }
    }
}

/// Runs `f` on the hook state, unless the hook is re-entered while the state is in use.
fn with_state(f: impl FnOnce(&mut HookState)) {
    HOOK.with(|cell| {
        if let Ok(mut state) = cell.try_borrow_mut()
            && let Some(state) = state.as_mut()
        {
            f(state);
        }
    });
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if u32::try_from(code) == Ok(HC_ACTION) {
        // SAFETY: for HC_ACTION, `lparam` points to a KBDLLHOOKSTRUCT that is valid during
        // the call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let own = info.flags.0 & LLKHF_INJECTED.0 != 0 && info.dwExtraInfo == OWN_EVENT;
        if !own {
            let message = u32::try_from(wparam.0).unwrap_or(0);
            let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
            with_state(|state| state.key(info.vkCode, info.scanCode, down));
        }
    }
    // SAFETY: passes the hook's arguments on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if u32::try_from(code) == Ok(HC_ACTION) {
        let message = u32::try_from(wparam.0).unwrap_or(0);
        if [
            WM_LBUTTONDOWN,
            WM_RBUTTONDOWN,
            WM_MBUTTONDOWN,
            WM_XBUTTONDOWN,
        ]
        .contains(&message)
        {
            with_state(HookState::click);
        }
    }
    // SAFETY: passes the hook's arguments on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// What the hooks keep between events.
struct HookState {
    events: Sender<KeyEvent>,
    /// Which keys are held, by virtual key code.
    down: [bool; 256],
    caps_lock: bool,
    /// The accent of a dead key, waiting for the next key.
    dead: Option<char>,
    /// The first half of a character above U+FFFF sent as `VK_PACKET`.
    high_surrogate: Option<u16>,
    foreground: HWND,
    /// Whether the focused control is a password field.
    secure: bool,
}

impl HookState {
    fn new(events: Sender<KeyEvent>) -> Self {
        // SAFETY: plain queries without pointers.
        let (caps, foreground) =
            unsafe { (GetKeyState(i32::from(VK_CAPITAL.0)), GetForegroundWindow()) };
        Self {
            events,
            down: [false; 256],
            caps_lock: caps & 1 != 0,
            dead: None,
            high_surrogate: None,
            foreground,
            secure: false,
        }
    }

    fn send(&self, event: KeyEvent) {
        // The receiver is gone only while the monitor is being dropped.
        let _ = self.events.send(event);
    }

    fn held(&self, keys: [VIRTUAL_KEY; 2]) -> bool {
        keys.iter().any(|key| self.down[usize::from(key.0 & 0xff)])
    }

    fn click(&mut self) {
        self.dead = None;
        self.send(KeyEvent::Reset(ResetCause::Click));
    }

    fn key(&mut self, vk: u32, scan: u32, down: bool) {
        let Ok(vk) = u16::try_from(vk & 0xff) else {
            return;
        };
        let index = usize::from(vk);
        if !down {
            self.down[index] = false;
            return;
        }
        let repeat = std::mem::replace(&mut self.down[index], true);
        let vk = VIRTUAL_KEY(vk);
        if vk == VK_CAPITAL && !repeat {
            self.caps_lock = !self.caps_lock;
        }
        if is_modifier(vk) {
            return;
        }
        self.follow_focus();
        if self.secure {
            return;
        }
        let control = self.held([VK_LCONTROL, VK_RCONTROL]);
        let alt = self.held([VK_LMENU, VK_RMENU]);
        let win = self.held([VK_LWIN, VK_RWIN]);
        // Control and Alt together are AltGr, which types characters.
        let modifiers = Modifiers {
            control: control && !alt,
            shift: self.held([VK_LSHIFT, VK_RSHIFT]),
            other: win || (alt && !control),
        };
        // Applications match shortcuts by virtual key, which follows the layout's letters.
        let paste_key = match vk {
            VK_V => PasteKey::V,
            VK_INSERT => PasteKey::Insert,
            _ => PasteKey::Other,
        };
        let chord = pc_chord(paste_key, modifiers);
        if chord != Chord::Plain {
            self.dead = None;
            self.send(classify(Key::Other, chord));
            return;
        }
        let Some(key) = self.translate(vk, scan) else {
            return;
        };
        let chord = if control && alt && !matches!(key, Key::Text(_)) {
            Chord::Shortcut
        } else {
            Chord::Plain
        };
        self.send(classify(key, chord));
    }

    /// Reports a change of the foreground window, and entering or leaving a password field.
    fn follow_focus(&mut self) {
        // SAFETY: takes no arguments.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != self.foreground {
            self.foreground = foreground;
            self.dead = None;
            self.send(KeyEvent::Reset(ResetCause::Focus));
        }
        let secure = is_password_field(foreground);
        if secure && !self.secure {
            self.dead = None;
            self.send(KeyEvent::Reset(ResetCause::SecureInput));
        }
        self.secure = secure;
    }

    /// What a key is in the foreground window's keyboard layout. `None` while a dead key
    /// waits for the next key.
    fn translate(&mut self, vk: VIRTUAL_KEY, scan: u32) -> Option<Key> {
        let simple = match vk {
            VK_BACK => Some(Key::Backspace),
            VK_RETURN => Some(Key::Enter),
            VK_TAB => Some(Key::Tab),
            VK_ESCAPE => Some(Key::Escape),
            VK_PACKET => return self.packet(scan),
            _ => None,
        };
        if let Some(key) = simple {
            self.dead = None;
            return Some(key);
        }
        let mut state = [0u8; 256];
        let pressed = |held: bool| if held { 0x80 } else { 0 };
        state[usize::from(VK_SHIFT.0)] = pressed(self.held([VK_LSHIFT, VK_RSHIFT]));
        state[usize::from(VK_CONTROL.0)] = pressed(self.held([VK_LCONTROL, VK_RCONTROL]));
        state[usize::from(VK_MENU.0)] = pressed(self.held([VK_LMENU, VK_RMENU]));
        state[usize::from(VK_CAPITAL.0)] = u8::from(self.caps_lock);
        let mut buffer = [0u16; 8];
        // SAFETY: plain Win32 calls; the state and buffer outlive the call, which writes at
        // most `buffer.len()` units.
        let written = unsafe {
            let thread = GetWindowThreadProcessId(self.foreground, None);
            let layout = GetKeyboardLayout(thread);
            ToUnicodeEx(
                u32::from(vk.0),
                scan,
                &state,
                &mut buffer,
                KEEP_KEYBOARD_STATE,
                Some(layout),
            )
        };
        if written < 0 {
            // A dead key: the buffer holds its accent.
            let accent = char::from_u32(u32::from(buffer[0]))?;
            if let Some(previous) = self.dead.take() {
                // Two dead keys in a row type both accents.
                return Some(Key::Text(format!("{previous}{accent}")));
            }
            self.dead = Some(accent);
            return None;
        }
        let length = usize::try_from(written).map_or(0, |length| length.min(buffer.len()));
        if length == 0 {
            self.dead = None;
            return Some(Key::Other);
        }
        let text = String::from_utf16_lossy(&buffer[..length]);
        Some(Key::Text(match self.dead.take() {
            Some(accent) => dead_key::combine(accent, &text),
            None => text,
        }))
    }

    /// A character typed through `VK_PACKET`, as on-screen keyboards and handwriting input
    /// send them: the scan code holds one UTF-16 unit.
    fn packet(&mut self, scan: u32) -> Option<Key> {
        let unit = u16::try_from(scan & 0xffff).ok()?;
        let units = match self.high_surrogate.take() {
            Some(high) => vec![high, unit],
            None if (0xd800..0xdc00).contains(&unit) => {
                self.high_surrogate = Some(unit);
                return None;
            }
            None => vec![unit],
        };
        Some(String::from_utf16(&units).map_or(Key::Other, Key::Text))
    }
}

fn is_modifier(vk: VIRTUAL_KEY) -> bool {
    [
        VK_SHIFT,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_CONTROL,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_MENU,
        VK_LMENU,
        VK_RMENU,
        VK_LWIN,
        VK_RWIN,
        VK_CAPITAL,
        VK_NUMLOCK,
        VK_SCROLL,
    ]
    .contains(&vk)
}

/// Whether the focused control of `window` is an edit control with the password style.
/// Toolkits that draw their own text fields, browsers among them, cannot be detected.
fn is_password_field(window: HWND) -> bool {
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
        ..GUITHREADINFO::default()
    };
    // SAFETY: `info` is initialised with its size and outlives the calls; the class name
    // buffer's length is passed along with it.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        if thread == 0 || GetGUIThreadInfo(thread, &raw mut info).is_err() {
            return false;
        }
        let focus = info.hwndFocus;
        if focus.is_invalid() || GetWindowLongW(focus, GWL_STYLE) & ES_PASSWORD == 0 {
            return false;
        }
        let mut class = [0u16; 64];
        let length = usize::try_from(GetClassNameW(focus, &mut class)).unwrap_or(0);
        // "Edit", the RichEdit classes and WinForms text boxes ("WindowsForms10.EDIT...").
        String::from_utf16_lossy(&class[..length.min(class.len())])
            .to_ascii_lowercase()
            .contains("edit")
    }
}

/// Sends keystrokes with `SendInput`.
pub(super) struct Injector;

#[allow(
    clippy::unnecessary_wraps,
    clippy::unused_self,
    reason = "the same interface on every platform"
)]
impl Injector {
    pub(super) fn new() -> Result<Self> {
        Ok(Self)
    }

    pub(super) fn send_backspaces(&self, count: usize) -> Result<()> {
        send(&taps(VK_BACK, count))
    }

    pub(super) fn send_left(&self, count: usize) -> Result<()> {
        send(&taps(VK_LEFT, count))
    }

    pub(super) fn send_chord(&self, keys: Keys) -> Result<()> {
        let modifiers: Vec<VIRTUAL_KEY> = keys
            .modifiers
            .iter()
            .map(|&modifier| match modifier {
                Modifier::Control => VK_CONTROL,
                Modifier::Shift => VK_SHIFT,
                Modifier::Command => VK_LWIN,
            })
            .collect();
        let main = match keys.key {
            ChordKey::V => VK_V,
            ChordKey::C => VK_C,
            ChordKey::Insert => VK_INSERT,
        };
        send(&chord(&modifiers, main))
    }
}

/// `modifiers` pressed in order around `vk`, and released in reverse order.
fn chord(modifiers: &[VIRTUAL_KEY], vk: VIRTUAL_KEY) -> Vec<INPUT> {
    let pressed = modifiers.iter().map(|&modifier| input(modifier, false));
    let released = modifiers
        .iter()
        .rev()
        .map(|&modifier| input(modifier, true));
    pressed
        .chain([input(vk, false), input(vk, true)])
        .chain(released)
        .collect()
}

fn taps(vk: VIRTUAL_KEY, count: usize) -> Vec<INPUT> {
    [input(vk, false), input(vk, true)].repeat(count)
}

/// A key press or release (`up`) labelled as ours.
fn input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    input_marked(vk, up, OWN_EVENT)
}

/// A key press or release (`up`) carrying `extra` as its `dwExtraInfo`.
fn input_marked(vk: VIRTUAL_KEY, up: bool, extra: usize) -> INPUT {
    // SAFETY: a lookup without pointers.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) };
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if matches!(vk, VK_LEFT | VK_INSERT | VK_LWIN) {
        // Extended keys. Without the flag, the left arrow and Insert are the keypad's.
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: u16::try_from(scan).unwrap_or(0),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: extra,
            },
        },
    }
}

/// Sends all inputs at once, so that no other input lands between them.
fn send(inputs: &[INPUT]) -> Result<()> {
    let size = i32::try_from(size_of::<INPUT>()).map_err(|err| Error::os("SendInput", err))?;
    // SAFETY: the inputs are fully initialised and `size` is the size of one.
    let sent = unsafe { SendInput(inputs, size) };
    if usize::try_from(sent).is_ok_and(|sent| sent == inputs.len()) {
        Ok(())
    } else {
        Err(Error::os("SendInput", windows::core::Error::from_thread()))
    }
}
