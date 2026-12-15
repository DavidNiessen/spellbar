//! The hyper key on Windows: a low-level keyboard hook swallows the key and presses Control,
//! Alt, Shift and the Windows key with `SendInput` while it is held. See
//! [`crate::keyboard::hyper`].
//!
//! The modifiers are sent from inside the hook, so they reach the input queue before any key
//! the user presses next. They carry their own `dwExtraInfo`, which the key monitor does not
//! skip, so that typing with the hyper key held counts as a shortcut there too.

use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_CAPITAL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL,
    VK_RMENU, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
    WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_XBUTTONDOWN,
};

use super::super::hyper::{HyperOptions, HyperTrigger, Machine, QuickPress, Release};
use super::{input_marked, send, unhook};
use crate::{Error, Result};

/// The `dwExtraInfo` of the keys the hyper key sends.
const HYPER_EVENT: usize = 0x4859_5045;

/// An unassigned virtual key, pressed between the modifiers going down and up when nothing
/// else was pressed, so that the Windows key alone does not open the Start menu.
const MASK_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// The modifiers the hyper key holds, in the order they go down.
const MODIFIERS: [VIRTUAL_KEY; 4] = [VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN];

thread_local! {
    /// The hook thread's state; hook procedures get no context pointer.
    static HOOK: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn trigger_key(trigger: HyperTrigger) -> VIRTUAL_KEY {
    match trigger {
        HyperTrigger::CapsLock => VK_CAPITAL,
        HyperTrigger::RightControl => VK_RCONTROL,
        HyperTrigger::RightAlt => VK_RMENU,
        HyperTrigger::RightMeta => VK_RWIN,
    }
}

/// Runs the hooks on their own thread until dropped.
pub(in crate::keyboard) struct Hyper {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Hyper {
    /// Starts the hooks. Nothing outlives the process, so there is no journal to keep.
    pub(in crate::keyboard) fn start(
        options: HyperOptions,
        _journal: Option<&std::path::Path>,
    ) -> Result<Self> {
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hyper-key".into())
            .spawn(move || run_hooks(options, &ready))
            .map_err(|err| Error::os("start the hyper key", err))?;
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
                Err(Error::os("start the hyper key", "the hook thread ended"))
            }
        }
    }
}

impl Hyper {
    /// Nothing to put back: the hooks ended with the process.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as on the platforms that change system state"
    )]
    pub(in crate::keyboard) fn recover(_saved: &serde_json::Value) -> Result<bool> {
        Ok(false)
    }
}

impl Drop for Hyper {
    fn drop(&mut self) {
        // SAFETY: posts a message without pointers to the hook thread, whose queue exists.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Err(err) = posted {
            log::warn!("could not stop the hyper key: {err}");
            return;
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("the hyper key panicked");
        }
    }
}

fn run_hooks(options: HyperOptions, ready: &Sender<Result<u32>>) {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid MSG. Peeking creates the thread's message queue, so that
    // the quit message posted by `Drop` cannot get lost.
    unsafe {
        let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE);
    }
    HOOK.set(Some(HookState {
        trigger: trigger_key(options.trigger),
        machine: Machine::new(options.quick_press),
    }));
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
    // A key held while stopping lets its modifiers go.
    HOOK.with(|cell| {
        if let Some(state) = cell.borrow_mut().as_mut()
            && let Some(release) = state.machine.release(Instant::now())
        {
            send_release(Release {
                quick: None,
                ..release
            });
        }
    });
    HOOK.set(None);
}

struct HookState {
    trigger: VIRTUAL_KEY,
    machine: Machine,
}

/// What the keyboard hook does with a key.
enum Verdict {
    Pass,
    Swallow,
}

impl HookState {
    fn key(&mut self, vk: u32, down: bool) -> Verdict {
        if vk != u32::from(self.trigger.0) {
            if down {
                self.machine.other_input();
            }
            return Verdict::Pass;
        }
        let now = Instant::now();
        if down {
            if self.machine.press(now) {
                let inputs: Vec<_> = MODIFIERS
                    .iter()
                    .map(|&key| input_marked(key, false, HYPER_EVENT))
                    .collect();
                if let Err(err) = send(&inputs) {
                    log::warn!("the hyper key could not press its modifiers: {err}");
                }
            }
        } else if let Some(release) = self.machine.release(now) {
            send_release(release);
        }
        Verdict::Swallow
    }
}

/// Lets the modifiers go, after the mask key when nothing else was pressed, then sends the
/// quick press key.
fn send_release(release: Release) {
    let mut inputs = Vec::with_capacity(8);
    if release.mask {
        inputs.push(input_marked(MASK_KEY, false, HYPER_EVENT));
        inputs.push(input_marked(MASK_KEY, true, HYPER_EVENT));
    }
    inputs.extend(
        MODIFIERS
            .iter()
            .rev()
            .map(|&key| input_marked(key, true, HYPER_EVENT)),
    );
    if release.quick == Some(QuickPress::Escape) {
        inputs.push(input_marked(VK_ESCAPE, false, HYPER_EVENT));
        inputs.push(input_marked(VK_ESCAPE, true, HYPER_EVENT));
    }
    if let Err(err) = send(&inputs) {
        log::warn!("the hyper key could not let its modifiers go: {err}");
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if u32::try_from(code) == Ok(HC_ACTION) {
        // SAFETY: for HC_ACTION, `lparam` points to a KBDLLHOOKSTRUCT that is valid during
        // the call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let ours = info.flags.0 & LLKHF_INJECTED.0 != 0 && info.dwExtraInfo == HYPER_EVENT;
        let message = u32::try_from(wparam.0).unwrap_or(0);
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if !ours && (down || up) {
            let mut verdict = Verdict::Pass;
            HOOK.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut()
                    && let Some(state) = state.as_mut()
                {
                    verdict = state.key(info.vkCode, down);
                }
            });
            if matches!(verdict, Verdict::Swallow) {
                return LRESULT(1);
            }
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
            HOOK.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut()
                    && let Some(state) = state.as_mut()
                {
                    state.machine.other_input();
                }
            });
        }
    }
    // SAFETY: passes the hook's arguments on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
