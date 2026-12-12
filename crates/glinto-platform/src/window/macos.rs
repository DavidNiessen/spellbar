//! macOS: windows of other applications through the Accessibility API, the window list of
//! the window server and the screens of `AppKit`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication, NSScreen,
    NSWorkspace,
};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize,
};
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerPID,
};

use super::{Display, Rect, WindowApp, WindowId, WindowInfo, WindowState};
use crate::{Error, Permission, Result};

/// How long an application gets to answer an accessibility request, in seconds. The system
/// default is six seconds, too long for a command the user waits for.
const MESSAGING_TIMEOUT: f32 = 1.0;
/// How long a window gets to leave full screen mode, which animates, before it is moved.
const LEAVE_FULLSCREEN_TIMEOUT: Duration = Duration::from_millis(1500);
/// Windows smaller than this in both directions are helpers, not documents.
const MIN_WINDOW_SIZE: f64 = 40.0;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    /// The window number of an accessibility window element. Not in the public headers, but
    /// the only link between the Accessibility API and the window server's window list; it
    /// has been stable since Mac OS X 10.6.
    fn _AXUIElementGetWindow(element: &AXUIElement, window: *mut u32) -> AXError;
}

/// The main dispatch queue, `dispatch_get_main_queue()`.
#[repr(C)]
struct DispatchQueue {
    _private: [u8; 0],
}

unsafe extern "C" {
    static _dispatch_main_q: DispatchQueue;
    fn dispatch_sync_f(
        queue: *const DispatchQueue,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

fn window_id(pid: i32, number: u32) -> WindowId {
    #[allow(clippy::cast_sign_loss, reason = "process IDs are positive")]
    let pid = pid as u32;
    WindowId::from_raw((u64::from(pid) << 32) | u64::from(number))
}

/// The process and the window number of an identifier; number 0 stands for the focused
/// window of the process.
fn split(window: WindowId) -> (i32, u32) {
    let raw = window.raw();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "unpacks what `window_id` packed"
    )]
    ((raw >> 32) as i32, raw as u32)
}

fn own_pid() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(i32::MAX)
}

fn ensure_trusted() -> Result<()> {
    // SAFETY: takes no arguments.
    if unsafe { AXIsProcessTrusted() } {
        Ok(())
    } else {
        Err(Error::PermissionDenied(Permission::Accessibility))
    }
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature on every platform"
)]
pub(super) fn front_window() -> Result<Option<WindowId>> {
    let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
        return Ok(None);
    };
    let pid = app.processIdentifier();
    if pid == own_pid() {
        return Ok(None);
    }
    // The window server lists windows front to back: the app's first normal window is its
    // front window. Asking the window server is quick and never waits for the app.
    let number = server_windows(CGWindowListOption::OptionOnScreenOnly)
        .into_iter()
        .find(|window| window.pid == pid && window.layer == 0)
        .map_or(0, |window| window.number);
    Ok(Some(window_id(pid, number)))
}

/// A window from the window server's list.
#[derive(Debug, Clone)]
struct ServerWindow {
    number: u32,
    pid: i32,
    layer: i64,
    name: String,
    bounds: (f64, f64, f64, f64),
}

/// The window server's windows, front to back.
fn server_windows(option: CGWindowListOption) -> Vec<ServerWindow> {
    let Some(list) =
        CGWindowListCopyWindowInfo(option | CGWindowListOption::ExcludeDesktopElements, 0)
    else {
        return Vec::new();
    };
    // SAFETY: the window list is an array of dictionaries with string keys.
    let list: &CFArray<CFDictionary<CFString, CFType>> = unsafe { list.cast_unchecked() };
    list.iter()
        .filter_map(|info| {
            // SAFETY: the keys are constants of the framework.
            let (number_key, pid_key, layer_key, name_key, bounds_key) = unsafe {
                (
                    kCGWindowNumber,
                    kCGWindowOwnerPID,
                    kCGWindowLayer,
                    kCGWindowName,
                    kCGWindowBounds,
                )
            };
            let number = |key: &CFString| info.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
            let bounds = info.get(bounds_key)?.downcast::<CFDictionary>().ok()?;
            // SAFETY: the bounds are a dictionary of numbers with string keys.
            let bounds: &CFDictionary<CFString, CFType> = unsafe { bounds.cast_unchecked() };
            let field = |name: &str| {
                bounds
                    .get(&CFString::from_str(name))?
                    .downcast::<CFNumber>()
                    .ok()?
                    .as_f64()
            };
            Some(ServerWindow {
                number: u32::try_from(number(number_key)?).ok()?,
                pid: i32::try_from(number(pid_key)?).ok()?,
                layer: number(layer_key).unwrap_or(0),
                name: info
                    .get(name_key)
                    .and_then(|name| name.downcast::<CFString>().ok())
                    .map(|name| name.to_string())
                    .unwrap_or_default(),
                bounds: (field("X")?, field("Y")?, field("Width")?, field("Height")?),
            })
        })
        .collect()
}

/// What the Accessibility API says about an application's windows, by window number.
struct AxWindow {
    title: String,
    minimized: bool,
}

/// An application in the Dock and its windows the Accessibility API knows.
type AppWindows = (WindowApp, HashMap<u32, AxWindow>);

fn ax_windows(pid: i32) -> HashMap<u32, AxWindow> {
    let app = application(pid);
    let Ok(windows) = attribute(&app, "AXWindows") else {
        return HashMap::new();
    };
    let Ok(windows) = windows.downcast::<CFArray>() else {
        return HashMap::new();
    };
    // SAFETY: `AXWindows` is an array of elements.
    let windows: &CFArray<AXUIElement> = unsafe { windows.cast_unchecked() };
    windows
        .iter()
        .filter_map(|element| {
            let number = number_of(&element)?;
            Some((
                number,
                AxWindow {
                    title: string_attribute(&element, "AXTitle").unwrap_or_default(),
                    minimized: bool_attribute(&element, "AXMinimized").unwrap_or(false),
                },
            ))
        })
        .collect()
}

pub(super) fn windows() -> Result<Vec<WindowInfo>> {
    ensure_trusted()?;
    let own = own_pid();
    let on_screen: Vec<u32> = server_windows(CGWindowListOption::OptionOnScreenOnly)
        .iter()
        .map(|window| window.number)
        .collect();
    let mut apps: HashMap<i32, Option<AppWindows>> = HashMap::new();
    let mut windows = Vec::new();
    for window in server_windows(CGWindowListOption::OptionAll) {
        let (_, _, width, height) = window.bounds;
        if window.layer != 0
            || window.pid == own
            || (width < MIN_WINDOW_SIZE && height < MIN_WINDOW_SIZE)
        {
            continue;
        }
        let Some((app, ax)) = apps
            .entry(window.pid)
            .or_insert_with(|| regular_app(window.pid).map(|app| (app, ax_windows(window.pid))))
        else {
            continue;
        };
        let ax_window = ax.get(&window.number);
        let shown = on_screen.contains(&window.number);
        // Apps keep windows off screen that are not documents; a window on another Space
        // shows only in the window server's list, and is told apart by its title (which
        // needs the Screen Recording permission).
        if !shown && ax_window.is_none() && window.name.is_empty() {
            continue;
        }
        let title = ax_window
            .map(|ax| ax.title.clone())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| window.name.clone());
        windows.push(WindowInfo {
            id: window_id(window.pid, window.number),
            title,
            app: app.clone(),
            minimized: ax_window.is_some_and(|ax| ax.minimized),
            other_desktop: (!shown && ax_window.is_none()).then(|| "Another Space".to_owned()),
        });
    }
    Ok(windows)
}

/// The application of a process that shows in the Dock, `None` for agents and daemons.
fn regular_app(pid: i32) -> Option<WindowApp> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
        return None;
    }
    let path = app
        .bundleURL()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()));
    let id = app
        .bundleIdentifier()
        .map(|id| id.to_string())
        .or_else(|| {
            path.as_ref()
                .map(|path| path.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let name = app
        .localizedName()
        .map_or_else(|| id.clone(), |name| name.to_string());
    Some(WindowApp {
        name,
        id,
        instance: None,
        pid: u32::try_from(pid).ok(),
        path,
    })
}

/// The accessibility element of an application, with the shorter messaging timeout.
fn application(pid: i32) -> CFRetained<AXUIElement> {
    // SAFETY: creating an element for a process ID has no preconditions.
    let app = unsafe { AXUIElement::new_application(pid) };
    // SAFETY: a plain setter on a valid element.
    let _ = unsafe { app.set_messaging_timeout(MESSAGING_TIMEOUT) };
    app
}

/// The accessibility element of a window.
fn element(window: WindowId) -> Result<(i32, CFRetained<AXUIElement>)> {
    ensure_trusted()?;
    let (pid, number) = split(window);
    if NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_none() {
        return Err(Error::WindowNotFound);
    }
    let app = application(pid);
    if number != 0 {
        let windows = attribute(&app, "AXWindows")
            .map_err(ax_error)?
            .downcast::<CFArray>()
            .map_err(|_| Error::os("AXWindows", "not a list"))?;
        // SAFETY: `AXWindows` is an array of elements.
        let windows: &CFArray<AXUIElement> = unsafe { windows.cast_unchecked() };
        return windows
            .iter()
            .find(|element| number_of(element) == Some(number))
            .map(|element| (pid, element))
            .ok_or(Error::WindowNotFound);
    }
    ["AXFocusedWindow", "AXMainWindow"]
        .into_iter()
        .find_map(|name| attribute(&app, name).ok()?.downcast::<AXUIElement>().ok())
        .map(|element| (pid, element))
        .ok_or(Error::WindowNotFound)
}

fn number_of(element: &AXUIElement) -> Option<u32> {
    let mut number = 0u32;
    // SAFETY: `number` outlives the call.
    let err = unsafe { _AXUIElementGetWindow(element, &raw mut number) };
    (err == AXError::Success && number != 0).then_some(number)
}

pub(super) fn state(window: WindowId) -> Result<WindowState> {
    let (_, element) = element(window)?;
    Ok(WindowState {
        frame: frame(&element)?,
        maximized: false,
        fullscreen: bool_attribute(&element, "AXFullScreen").unwrap_or(false),
        minimized: bool_attribute(&element, "AXMinimized").unwrap_or(false),
    })
}

fn frame(element: &AXUIElement) -> Result<Rect> {
    let mut point = CGPoint::default();
    let mut size = CGSize::default();
    read_value(element, "AXPosition", AXValueType::CGPoint, &mut point)?;
    read_value(element, "AXSize", AXValueType::CGSize, &mut size)?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "screen coordinates fit in an i32"
    )]
    Ok(Rect::new(
        point.x.round() as i32,
        point.y.round() as i32,
        size.width.round() as i32,
        size.height.round() as i32,
    ))
}

pub(super) fn set_frame(window: WindowId, rect: Rect) -> Result<()> {
    let (_, element) = element(window)?;
    if bool_attribute(&element, "AXFullScreen").unwrap_or(false) {
        set_attribute(&element, "AXFullScreen", CFBoolean::new(false)).map_err(ax_error)?;
        let deadline = Instant::now() + LEAVE_FULLSCREEN_TIMEOUT;
        while bool_attribute(&element, "AXFullScreen").unwrap_or(false) && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let point = CGPoint::new(f64::from(rect.x), f64::from(rect.y));
    let size = CGSize::new(f64::from(rect.width), f64::from(rect.height));
    // Size, move, size again: a window keeps on its display while it is sized, so a frame on
    // another (smaller) display is only reached after the move.
    write_value(&element, "AXSize", AXValueType::CGSize, &size)?;
    write_value(&element, "AXPosition", AXValueType::CGPoint, &point)?;
    write_value(&element, "AXSize", AXValueType::CGSize, &size)
}

pub(super) fn displays() -> Result<Vec<Display>> {
    on_main_thread(|mtm| {
        let screens = NSScreen::screens(mtm);
        // Screen coordinates start at the bottom left of the primary screen, the first one.
        let Some(primary) = screens.firstObject() else {
            return Vec::new();
        };
        let primary_top = primary.frame().size.height;
        let flip = |rect: objc2_foundation::NSRect| {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "screen coordinates fit in an i32"
            )]
            let value = |value: f64| value.round() as i32;
            Rect::new(
                value(rect.origin.x),
                value(primary_top - rect.origin.y - rect.size.height),
                value(rect.size.width),
                value(rect.size.height),
            )
        };
        screens
            .iter()
            .map(|screen| Display {
                frame: flip(screen.frame()),
                work_area: flip(screen.visibleFrame()),
            })
            .collect()
    })
}

/// Runs `work` on the main thread, where `AppKit` screens live, and waits for it. The main
/// thread must be running its run loop (any app's event loop does), not waiting for the
/// caller.
fn on_main_thread<R, F>(work: F) -> Result<R>
where
    F: FnOnce(MainThreadMarker) -> R + Send,
    R: Send,
{
    struct Job<F, R> {
        work: Option<F>,
        result: Option<R>,
    }
    extern "C" fn run<F, R>(context: *mut c_void)
    where
        F: FnOnce(MainThreadMarker) -> R,
    {
        // SAFETY: `context` is the `Job` below, which outlives the synchronous dispatch.
        let job = unsafe { &mut *context.cast::<Job<F, R>>() };
        // SAFETY: the main queue runs on the main thread.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        if let Some(work) = job.work.take() {
            job.result = Some(work(mtm));
        }
    }
    if let Some(mtm) = MainThreadMarker::new() {
        return Ok(work(mtm));
    }
    let mut job = Job {
        work: Some(work),
        result: None,
    };
    // SAFETY: the main queue is a static of libdispatch; the job lives until the call
    // returns, which it does only after `run` finished.
    unsafe {
        dispatch_sync_f(
            &raw const _dispatch_main_q,
            (&raw mut job).cast(),
            run::<F, R>,
        );
    }
    job.result
        .ok_or_else(|| Error::os("dispatch_sync_f", "the main thread did not run the job"))
}

pub(super) fn minimize(window: WindowId) -> Result<()> {
    let (_, element) = element(window)?;
    set_attribute(&element, "AXMinimized", CFBoolean::new(true)).map_err(ax_error)
}

pub(super) fn toggle_fullscreen(window: WindowId) -> Result<()> {
    let (_, element) = element(window)?;
    let fullscreen = bool_attribute(&element, "AXFullScreen").unwrap_or(false);
    set_attribute(&element, "AXFullScreen", CFBoolean::new(!fullscreen)).map_err(ax_error)
}

pub(super) fn close(window: WindowId) -> Result<()> {
    let (_, element) = element(window)?;
    let button = attribute(&element, "AXCloseButton")
        .map_err(ax_error)?
        .downcast::<AXUIElement>()
        .map_err(|_| Error::unsupported("this window has no close button"))?;
    perform(&button, "AXPress").map_err(ax_error)
}

pub(super) fn focus(window: WindowId) -> Result<()> {
    let (pid, number) = split(window);
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or(Error::WindowNotFound)?;
    match element(window) {
        Ok((_, element)) => {
            if bool_attribute(&element, "AXMinimized").unwrap_or(false) {
                let _ = set_attribute(&element, "AXMinimized", CFBoolean::new(false));
            }
            let _ = set_attribute(&element, "AXMain", CFBoolean::new(true));
            let _ = perform(&element, "AXRaise");
        }
        // A window on another Space is not in the app's accessibility tree: activating the
        // app switches to a Space with its windows.
        Err(Error::WindowNotFound) if number != 0 => {}
        Err(err) => return Err(err),
    }
    // Activating through the Accessibility API works while another app is active, where
    // `activateWithOptions` may be refused since macOS 14.
    let activated = set_attribute(&application(pid), "AXFrontmost", CFBoolean::new(true)).is_ok();
    if !activated && !app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows) {
        return Err(Error::os(
            "activate",
            "the application could not be activated",
        ));
    }
    Ok(())
}

pub(super) fn quit_app(window: WindowId) -> Result<()> {
    let (pid, _) = split(window);
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or(Error::WindowNotFound)?;
    if app.terminate() {
        Ok(())
    } else {
        Err(Error::os(
            "terminate",
            "the application could not be asked to quit",
        ))
    }
}

/// The value of an element's attribute.
fn attribute(element: &AXUIElement, name: &str) -> Result<CFRetained<CFType>, AXError> {
    let name = CFString::from_str(name);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid place for the result, which the call leaves null or sets to
    // a value the caller owns.
    let err = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };
    if err != AXError::Success {
        return Err(err);
    }
    let value = NonNull::new(value.cast_mut()).ok_or(AXError::NoValue)?;
    // SAFETY: a "copy" function returns a value with a reference the caller owns.
    Ok(unsafe { CFRetained::from_raw(value) })
}

fn bool_attribute(element: &AXUIElement, name: &str) -> Option<bool> {
    Some(
        attribute(element, name)
            .ok()?
            .downcast::<CFBoolean>()
            .ok()?
            .as_bool(),
    )
}

fn string_attribute(element: &AXUIElement, name: &str) -> Option<String> {
    Some(
        attribute(element, name)
            .ok()?
            .downcast::<CFString>()
            .ok()?
            .to_string(),
    )
}

fn set_attribute(element: &AXUIElement, name: &str, value: &CFType) -> Result<(), AXError> {
    // SAFETY: a valid element, name and value.
    let err = unsafe { element.set_attribute_value(&CFString::from_str(name), value) };
    if err == AXError::Success {
        Ok(())
    } else {
        Err(err)
    }
}

fn perform(element: &AXUIElement, action: &str) -> Result<(), AXError> {
    // SAFETY: a valid element and action name.
    let err = unsafe { element.perform_action(&CFString::from_str(action)) };
    if err == AXError::Success {
        Ok(())
    } else {
        Err(err)
    }
}

/// Reads a point or size attribute into `out`, whose type matches `kind`.
fn read_value<T>(element: &AXUIElement, name: &str, kind: AXValueType, out: &mut T) -> Result<()> {
    let value = attribute(element, name)
        .map_err(ax_error)?
        .downcast::<AXValue>()
        .map_err(|_| Error::os("AXValue", format!("{name} is not a value")))?;
    // SAFETY: `out` is a valid place of the type `kind` describes.
    let read = unsafe { value.value(kind, NonNull::from(out).cast()) };
    if read {
        Ok(())
    } else {
        Err(Error::os("AXValue", format!("{name} has another type")))
    }
}

/// Writes a point or size attribute from `value`, whose type matches `kind`.
fn write_value<T>(element: &AXUIElement, name: &str, kind: AXValueType, value: &T) -> Result<()> {
    // SAFETY: `value` is a valid value of the type `kind` describes; the call copies it.
    let wrapped = unsafe { AXValue::new(kind, NonNull::from(value).cast()) }
        .ok_or_else(|| Error::os("AXValueCreate", "could not wrap the value"))?;
    set_attribute(element, name, &wrapped).map_err(ax_error)
}

fn ax_error(err: AXError) -> Error {
    match err {
        AXError::APIDisabled => Error::PermissionDenied(Permission::Accessibility),
        AXError::InvalidUIElement => Error::WindowNotFound,
        AXError::AttributeUnsupported | AXError::ActionUnsupported => {
            Error::unsupported("the window does not allow this")
        }
        AXError::CannotComplete => Error::os("Accessibility", "the application did not answer"),
        other => Error::os("Accessibility", format!("error {}", other.0)),
    }
}
