//! The hyper key on macOS: `hidutil` maps the key to F18 for this login session, and an
//! active event tap swallows F18 and adds the four modifier flags to every key and click while
//! it is held. See [`crate::keyboard::hyper`].

use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType, CGPreflightListenEventAccess,
    CGPreflightPostEventAccess,
};

use super::super::hyper::{
    HyperOptions, HyperTrigger, Machine, QuickPress, hidutil_journal, key_mappings_json,
    parse_hidutil_journal, parse_key_mappings, remove_journal, save_journal,
};
use super::{OWN_EVENT, RunLoop, own_source, post, vk};
use crate::{Error, Permission, Result};

/// The system's remapping tool.
const HIDUTIL: &str = "/usr/bin/hidutil";
/// HID usage of F18, which the hyper key becomes: no keyboard has it, and applications leave
/// it alone.
const F18_USAGE: u64 = 0x7_0000_006D;
/// `kVK_F18`.
const F18: u16 = 0x4F;
/// How often the tap thread checks for a stop request.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// HID usage (page 7) of a trigger key.
fn usage(trigger: HyperTrigger) -> u64 {
    0x7_0000_0000
        + match trigger {
            HyperTrigger::CapsLock => 0x39,
            HyperTrigger::RightControl => 0xE4,
            HyperTrigger::RightAlt => 0xE6,
            HyperTrigger::RightMeta => 0xE7,
        }
}

/// The modifier flags the hyper key holds.
fn hyper_flags() -> CGEventFlags {
    CGEventFlags::MaskCommand
        | CGEventFlags::MaskControl
        | CGEventFlags::MaskAlternate
        | CGEventFlags::MaskShift
}

/// The hyper key: the remapping and the tap thread, both undone on drop.
pub(in crate::keyboard) struct Hyper {
    stop: Arc<AtomicBool>,
    run_loop: RunLoop,
    thread: Option<JoinHandle<()>>,
    /// The session's mappings before ours, put back on drop.
    previous: Vec<(u64, u64)>,
    /// Where `previous` is saved while the key is taken over.
    journal: Option<PathBuf>,
}

impl Hyper {
    pub(in crate::keyboard) fn start(
        options: HyperOptions,
        journal: Option<&Path>,
    ) -> Result<Self> {
        if !CGPreflightListenEventAccess() {
            return Err(Error::PermissionDenied(Permission::InputMonitoring));
        }
        if !CGPreflightPostEventAccess() {
            return Err(Error::PermissionDenied(Permission::Accessibility));
        }
        let previous = read_mappings()?;
        let source = usage(options.trigger);
        let mut mappings: Vec<(u64, u64)> = previous
            .iter()
            .copied()
            .filter(|(from, _)| *from != source)
            .collect();
        mappings.push((source, F18_USAGE));
        if let Some(journal) = journal {
            save_journal(journal, &hidutil_journal(source, &previous))?;
        }
        if let Err(err) = write_mappings(&mappings) {
            give_back(&previous, journal);
            return Err(err);
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (ready, started) = mpsc::channel();
        let quick_press = options.quick_press;
        let thread = std::thread::Builder::new()
            .name("hyper-key".into())
            .spawn(move || run_tap(quick_press, &stopped, &ready))
            .map_err(|err| Error::os("start the hyper key", err));
        let thread = match thread {
            Ok(thread) => thread,
            Err(err) => {
                give_back(&previous, journal);
                return Err(err);
            }
        };
        match started.recv() {
            Ok(Ok(run_loop)) => Ok(Self {
                stop,
                run_loop,
                thread: Some(thread),
                previous,
                journal: journal.map(Path::to_owned),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                give_back(&previous, journal);
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                give_back(&previous, journal);
                Err(Error::os("start the hyper key", "the tap thread ended"))
            }
        }
    }
}

impl Drop for Hyper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.run_loop.0.stop();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("the hyper key panicked");
        }
        give_back(&self.previous, self.journal.as_deref());
    }
}

/// Puts `previous` back and, once it is, deletes the journal.
fn give_back(previous: &[(u64, u64)], journal: Option<&Path>) {
    if restore(previous)
        && let Some(journal) = journal
    {
        remove_journal(journal);
    }
}

impl Hyper {
    /// Puts back the mappings a journal saved, if the key is still mapped to F18.
    pub(in crate::keyboard) fn recover(saved: &serde_json::Value) -> Result<bool> {
        let Some((source, previous)) = parse_hidutil_journal(saved) else {
            return Ok(false);
        };
        let current = read_mappings()?;
        if !current.contains(&(source, F18_USAGE)) {
            return Ok(false);
        }
        // Mappings of other keys made since stay; ours goes back to what it was.
        let mut mappings: Vec<(u64, u64)> = current
            .into_iter()
            .filter(|(from, _)| *from != source)
            .collect();
        mappings.extend(previous.into_iter().filter(|(from, _)| *from == source));
        write_mappings(&mappings)?;
        Ok(true)
    }
}

/// Puts the mappings back as they were, logging a failure: there is nobody to tell. Returns
/// whether it did.
fn restore(previous: &[(u64, u64)]) -> bool {
    match write_mappings(previous) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("could not give the hyper key back: {err}");
            false
        }
    }
}

fn read_mappings() -> Result<Vec<(u64, u64)>> {
    let output = Command::new(HIDUTIL)
        .args(["property", "--get", "UserKeyMapping"])
        .output()
        .map_err(|err| Error::os("hidutil", err))?;
    if !output.status.success() {
        return Err(Error::os(
            "hidutil",
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(parse_key_mappings(&String::from_utf8_lossy(&output.stdout)))
}

fn write_mappings(mappings: &[(u64, u64)]) -> Result<()> {
    let output = Command::new(HIDUTIL)
        .args(["property", "--set", &key_mappings_json(mappings)])
        .output()
        .map_err(|err| Error::os("hidutil", err))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::os(
            "hidutil",
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// Creates the active tap, reports the run loop through `ready` and runs it until `stop`.
fn run_tap(quick_press: QuickPress, stop: &AtomicBool, ready: &Sender<Result<RunLoop>>) {
    let state = Box::new(TapState {
        machine: RefCell::new(Machine::new(quick_press)),
        tap: OnceCell::new(),
    });
    let mask: CGEventMask = [
        CGEventType::KeyDown,
        CGEventType::KeyUp,
        CGEventType::FlagsChanged,
        CGEventType::LeftMouseDown,
        CGEventType::LeftMouseUp,
        CGEventType::RightMouseDown,
        CGEventType::RightMouseUp,
        CGEventType::OtherMouseDown,
        CGEventType::OtherMouseUp,
    ]
    .iter()
    .fold(0, |mask, kind| mask | 1 << kind.0);
    let user_info: *const TapState = &raw const *state;
    // SAFETY: `tap_callback` matches the callback type, and `user_info` points to `state`,
    // which outlives the tap: the tap is invalidated below, before `state` is dropped.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(tap_callback),
            user_info.cast_mut().cast::<c_void>(),
        )
    };
    let Some(tap) = tap else {
        let _ = ready.send(Err(Error::PermissionDenied(Permission::Accessibility)));
        return;
    };
    let (Some(source), Some(run_loop)) = (
        CFMachPort::new_run_loop_source(None, Some(&tap), 0),
        CFRunLoop::current(),
    ) else {
        tap.invalidate();
        let _ = ready.send(Err(Error::os(
            "CFRunLoop",
            "could not schedule the event tap",
        )));
        return;
    };
    // SAFETY: reading constants that Core Foundation initialises before any code runs.
    let (common_modes, default_mode) = unsafe { (kCFRunLoopCommonModes, kCFRunLoopDefaultMode) };
    run_loop.add_source(Some(&source), common_modes);
    let _ = state.tap.set(tap.clone());
    CGEvent::tap_enable(&tap, true);
    if ready.send(Ok(RunLoop(run_loop.clone()))).is_err() {
        return;
    }
    while !stop.load(Ordering::Acquire) {
        CFRunLoop::run_in_mode(default_mode, POLL_INTERVAL.as_secs_f64(), false);
    }
    CGEvent::tap_enable(&tap, false);
    run_loop.remove_source(Some(&source), common_modes);
    tap.invalidate();
}

/// What the tap callback works with. Lives on the tap thread.
struct TapState {
    machine: RefCell<Machine>,
    /// The tap itself, to enable it again when the system disables it.
    tap: OnceCell<CFRetained<CFMachPort>>,
}

/// What the tap does with an event.
enum Verdict {
    /// Let it through as it is.
    Pass,
    /// Let it through with the hyper modifiers added.
    AddFlags,
    /// Swallow it.
    Drop,
}

impl TapState {
    fn handle(&self, kind: CGEventType, event: &CGEvent) -> Verdict {
        let event = Some(event);
        let mut machine = self.machine.borrow_mut();
        match kind {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                if let Some(tap) = self.tap.get() {
                    CGEvent::tap_enable(tap, true);
                }
                Verdict::Pass
            }
            _ if CGEvent::integer_value_field(event, CGEventField::EventSourceUserData)
                == OWN_EVENT =>
            {
                Verdict::Pass
            }
            CGEventType::KeyDown | CGEventType::KeyUp => {
                let keycode =
                    CGEvent::integer_value_field(event, CGEventField::KeyboardEventKeycode);
                let down = kind == CGEventType::KeyDown;
                if keycode == i64::from(F18) {
                    if down {
                        machine.press(Instant::now());
                    } else if let Some(release) = machine.release(Instant::now())
                        && release.quick == Some(QuickPress::Escape)
                    {
                        drop(machine);
                        send_escape();
                    }
                    return Verdict::Drop;
                }
                if down {
                    machine.other_input();
                }
                if machine.held() {
                    Verdict::AddFlags
                } else {
                    Verdict::Pass
                }
            }
            CGEventType::LeftMouseDown
            | CGEventType::RightMouseDown
            | CGEventType::OtherMouseDown => {
                machine.other_input();
                if machine.held() {
                    Verdict::AddFlags
                } else {
                    Verdict::Pass
                }
            }
            _ if machine.held() => Verdict::AddFlags,
            _ => Verdict::Pass,
        }
    }
}

/// Posts Escape for a quick press, from an event source labelled as ours.
fn send_escape() {
    let result = own_source().and_then(|source| post(&source, vk::ESCAPE, CGEventFlags::empty()));
    if let Err(err) = result {
        log::warn!("the hyper key could not press Escape: {err}");
    }
}

/// Called by the system on the tap thread for every event the tap listens to.
unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `user_info` is the `TapState` that `run_tap` keeps alive while the tap exists,
    // and the system passes an event that is valid for the duration of the call.
    let (state, event_ref) = unsafe { (&*user_info.cast::<TapState>(), event.as_ref()) };
    match state.handle(kind, event_ref) {
        Verdict::Pass => event.as_ptr(),
        Verdict::AddFlags => {
            let flags = CGEvent::flags(Some(event_ref)) | hyper_flags();
            CGEvent::set_flags(Some(event_ref), flags);
            event.as_ptr()
        }
        Verdict::Drop => std::ptr::null_mut(),
    }
}
