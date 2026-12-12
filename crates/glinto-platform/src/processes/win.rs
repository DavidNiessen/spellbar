//! Quitting processes on Windows.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

use crate::{Error, Result};

/// What [`close_windows`] collects while enumerating.
struct Search {
    pid: u32,
    windows: Vec<HWND>,
}

/// Asks the visible top-level windows of `pid` to close, as clicking their close buttons
/// would. A process without one (a service, a console tool) cannot be asked.
pub(super) fn close_windows(pid: u32) -> Result<()> {
    let mut search = Search {
        pid,
        windows: Vec::new(),
    };
    // SAFETY: the callback only runs during the call and gets a pointer to `search`, which
    // outlives it.
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut search) as isize),
        );
    }
    if search.windows.is_empty() {
        return Err(Error::Unsupported(
            "quitting a process without windows; force quit it instead".into(),
        ));
    }
    for window in search.windows {
        // SAFETY: posting to a window handle that may have closed meanwhile only fails.
        unsafe {
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|error| {
                Error::Os {
                    api: "PostMessageW",
                    message: error.to_string(),
                }
            })?;
        }
    }
    Ok(())
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Search` that `close_windows` passed.
    let search = unsafe { &mut *(data.0 as *mut Search) };
    let mut owner = 0;
    // SAFETY: plain queries of a window handle the system gave us.
    unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut owner));
        if owner == search.pid && IsWindowVisible(window).as_bool() {
            search.windows.push(window);
        }
    }
    BOOL(1)
}

/// Ends `pid` at once.
pub(super) fn terminate(pid: u32) -> Result<()> {
    let os = |api: &'static str, error: windows::core::Error| Error::Os {
        api,
        message: error.to_string(),
    };
    // SAFETY: the handle is closed below whatever happens.
    unsafe {
        let process =
            OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|error| os("OpenProcess", error))?;
        let ended = TerminateProcess(process, 1).map_err(|error| os("TerminateProcess", error));
        let _ = CloseHandle(process);
        ended
    }
}
