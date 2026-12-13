//! Windows: top-level windows through Win32, filtered like the task switcher, and virtual
//! desktops through `IVirtualDesktopManager`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GetAncestor,
    GetForegroundWindow, GetLastActivePopup, GetShellWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    MONITORINFOF_PRIMARY, PostMessageW, SW_MINIMIZE, SW_RESTORE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, WM_CLOSE, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, GUID, PCWSTR, PWSTR, w};

use super::{Display, Rect, WindowApp, WindowId, WindowInfo, WindowState};
use crate::apps::ComGuard;
use crate::{Error, Result};

/// The frame host of packaged (UWP) apps: the app's own window is a child from another
/// process.
const FRAME_HOST: &str = "applicationframehost.exe";
/// Where Explorer keeps the virtual desktops: their order and their names.
const DESKTOPS_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");

pub(crate) fn hwnd(window: WindowId) -> Result<HWND> {
    let raw = usize::try_from(window.raw()).map_err(|_| Error::WindowNotFound)?;
    let hwnd = HWND(raw as *mut c_void);
    // SAFETY: IsWindow accepts any value and only checks it.
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        Ok(hwnd)
    } else {
        Err(Error::WindowNotFound)
    }
}

fn id(hwnd: HWND) -> WindowId {
    WindowId::from_raw(hwnd.0 as usize as u64)
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    pid
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature on every platform"
)]
pub(super) fn front_window() -> Result<Option<WindowId>> {
    // SAFETY: no preconditions.
    let window = unsafe { GetForegroundWindow() };
    // SAFETY: no preconditions.
    if window.is_invalid() || window == unsafe { GetShellWindow() } {
        return Ok(None);
    }
    if pid_of(window) == std::process::id() {
        return Ok(None);
    }
    Ok(Some(id(window)))
}

pub(super) fn windows() -> Result<Vec<WindowInfo>> {
    let _com = ComGuard::new();
    // SAFETY: creating the documented shell object; failure leaves desktops unknown.
    let desktops: Option<IVirtualDesktopManager> =
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during the call and gets a pointer to `handles`.
    unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM(std::ptr::from_mut(&mut handles) as isize),
        )
    }
    .map_err(|err| Error::os("EnumWindows", err))?;
    let own_pid = std::process::id();
    // SAFETY: no preconditions.
    let shell = unsafe { GetShellWindow() };
    let desktop_order = desktop_order();
    let mut windows = Vec::new();
    for window in handles {
        if window == shell || pid_of(window) == own_pid || !is_switchable(window) {
            continue;
        }
        let other_desktop = match cloaked(window) {
            0 => None,
            // Explorer cloaks the windows of other virtual desktops.
            DWM_CLOAKED_SHELL => {
                let Some(desktop) = desktops
                    .as_ref()
                    .and_then(|manager| other_desktop(manager, window))
                else {
                    continue;
                };
                Some(desktop_name(desktop, &desktop_order))
            }
            // Hidden by the app (suspended packaged apps) or inherited from the owner.
            _ => continue,
        };
        let app = window_app(window);
        if app.pid == Some(own_pid) {
            continue;
        }
        windows.push(WindowInfo {
            id: id(window),
            title: window_text(window),
            app,
            // SAFETY: a valid window handle.
            minimized: unsafe { IsIconic(window) }.as_bool(),
            other_desktop,
        });
    }
    Ok(windows)
}

/// `EnumWindows` callback: collects every top-level window, front to back.
unsafe extern "system" fn collect_window(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the `Vec` passed by `windows`, alive for the whole enumeration.
    let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    list.push(window);
    TRUE
}

/// Whether the task switcher would list the window: visible, not a tool window, and the
/// window its owner chain shows (the last active popup of its root owner).
fn is_switchable(window: HWND) -> bool {
    // SAFETY: valid window handles from EnumWindows; the calls only read window state.
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return false;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the extended style is a 32-bit field"
        )]
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        if style & WS_EX_APPWINDOW.0 != 0 {
            return true;
        }
        if style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        let mut walk = GetAncestor(window, GA_ROOTOWNER);
        if walk.is_invalid() {
            walk = window;
        }
        loop {
            let popup = GetLastActivePopup(walk);
            if popup == walk || IsWindowVisible(popup).as_bool() {
                walk = popup;
                break;
            }
            walk = popup;
        }
        walk == window
    }
}

/// The `DWMWA_CLOAKED` reason, 0 when the window is not cloaked.
fn cloaked(window: HWND) -> u32 {
    let mut reason = 0u32;
    // SAFETY: `reason` is a u32, the attribute's documented type, and outlives the call.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut reason).cast(),
            u32::try_from(size_of::<u32>()).unwrap_or(4),
        )
    };
    if read.is_ok() { reason } else { 0 }
}

/// The virtual desktop of a window that is not on the current one; `None` when it is on the
/// current desktop or on none (a cloaked window that is not really shown anywhere).
fn other_desktop(manager: &IVirtualDesktopManager, window: HWND) -> Option<GUID> {
    // SAFETY: a valid window handle and a live COM object.
    unsafe {
        if manager
            .IsWindowOnCurrentVirtualDesktop(window)
            .is_ok_and(BOOL::as_bool)
        {
            return None;
        }
        manager
            .GetWindowDesktopId(window)
            .ok()
            .filter(|desktop| *desktop != GUID::zeroed())
    }
}

/// The virtual desktops in Explorer's order, from the registry.
fn desktop_order() -> Vec<GUID> {
    let bytes = registry_value(DESKTOPS_KEY, w!("VirtualDesktopIDs"), RRF_RT_REG_BINARY)
        .unwrap_or_default();
    bytes
        .chunks_exact(16)
        .filter_map(|chunk| {
            let raw: [u8; 16] = chunk.try_into().ok()?;
            Some(guid_from_bytes(raw))
        })
        .collect()
}

/// A GUID as the registry stores it: three little-endian fields and eight bytes.
fn guid_from_bytes(raw: [u8; 16]) -> GUID {
    let mut data4 = [0u8; 8];
    data4.copy_from_slice(&raw[8..]);
    GUID::from_values(
        u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
        u16::from_le_bytes([raw[4], raw[5]]),
        u16::from_le_bytes([raw[6], raw[7]]),
        data4,
    )
}

/// The name the user gave a desktop, or "Desktop N" by its place in Explorer's order.
fn desktop_name(desktop: GUID, order: &[GUID]) -> String {
    let key: Vec<u16> = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{{{desktop:?}}}"
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();
    let name = registry_value(PCWSTR(key.as_ptr()), w!("Name"), RRF_RT_REG_SZ)
        .map(|bytes| {
            let wide: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|&unit| unit != 0)
                .collect();
            String::from_utf16_lossy(&wide)
        })
        .filter(|name| !name.trim().is_empty());
    name.or_else(|| {
        let index = order.iter().position(|&known| known == desktop)?;
        Some(format!("Desktop {}", index + 1))
    })
    .unwrap_or_else(|| "Another Desktop".to_owned())
}

fn registry_value(
    key: PCWSTR,
    name: PCWSTR,
    kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
) -> Option<Vec<u8>> {
    let mut size = 0u32;
    // SAFETY: a size query with valid strings; `size` outlives the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            kind,
            None,
            None,
            Some(&raw mut size),
        )
    };
    if status != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` holds `size` bytes, as the call is told.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            kind,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    (status == ERROR_SUCCESS).then(|| {
        data.truncate(size as usize);
        data
    })
}

fn window_text(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer outlives the call, which is given its length.
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(len).unwrap_or(0)])
}

/// The application of a window. Packaged apps run in a frame of the frame host; their own
/// process owns the core window inside it.
fn window_app(window: HWND) -> WindowApp {
    let mut pid = pid_of(window);
    let mut path = process_path(pid);
    if path.as_ref().is_some_and(|path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(FRAME_HOST))
    }) && let Some(child_pid) = packaged_app_pid(window, pid)
    {
        pid = child_pid;
        path = process_path(pid).or(path);
    }
    let name = path
        .as_deref()
        .and_then(file_description)
        .or_else(|| {
            path.as_ref()
                .and_then(|path| path.file_stem())
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| window_text(window));
    WindowApp {
        name,
        id: path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        instance: None,
        pid: (pid != 0).then_some(pid),
        path,
    }
}

/// The process of the packaged app inside a frame host window: the first child window that
/// belongs to another process.
fn packaged_app_pid(frame: HWND, host_pid: u32) -> Option<u32> {
    struct Search {
        host_pid: u32,
        found: u32,
    }
    unsafe extern "system" fn visit(child: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` below, alive during the enumeration.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let pid = pid_of(child);
        if pid != 0 && pid != search.host_pid {
            search.found = pid;
            return BOOL(0);
        }
        TRUE
    }
    let mut search = Search { host_pid, found: 0 };
    // SAFETY: the callback only runs during the call and gets a pointer to `search`.
    let _ = unsafe {
        EnumChildWindows(
            Some(frame),
            Some(visit),
            LPARAM(std::ptr::from_mut(&mut search) as isize),
        )
    };
    (search.found != 0).then_some(search.found)
}

fn process_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    // SAFETY: the handle is closed before returning; the buffer outlives the call that fills
    // it, with its length passed in.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = vec![0u16; 32 * 1024];
        let mut len = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let queried = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut len,
        );
        let _ = CloseHandle(process);
        queried.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len as usize],
        )))
    }
}

/// The `FileDescription` of an executable's version resource, which names the application
/// for people ("Microsoft Edge" for `msedge.exe`).
fn file_description(path: &Path) -> Option<String> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let file = PCWSTR(wide.as_ptr());
    // SAFETY: a valid string; the size query has no other preconditions.
    let size = unsafe { GetFileVersionInfoSizeW(file, None) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: `block` holds `size` bytes, as the call is told.
    unsafe { GetFileVersionInfoW(file, None, size, block.as_mut_ptr().cast()) }.ok()?;
    let query = |sub_block: &str| -> Option<(*const u8, u32)> {
        let sub_block: Vec<u16> = sub_block.encode_utf16().chain(std::iter::once(0)).collect();
        let mut pointer: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: `block` is a version resource read above; the returned pointer points into
        // it and is only used while it lives.
        let found = unsafe {
            VerQueryValueW(
                block.as_ptr().cast(),
                PCWSTR(sub_block.as_ptr()),
                &raw mut pointer,
                &raw mut len,
            )
        };
        (found.as_bool() && !pointer.is_null() && len > 0)
            .then_some((pointer.cast_const().cast(), len))
    };
    let (translations, bytes) = query(r"\VarFileInfo\Translation")?;
    // SAFETY: the translation table is `bytes` long and lies inside `block`.
    let table = unsafe { std::slice::from_raw_parts(translations, bytes as usize) };
    table.chunks_exact(4).find_map(|entry| {
        let language = u16::from_le_bytes([entry[0], entry[1]]);
        let code_page = u16::from_le_bytes([entry[2], entry[3]]);
        let (text, units) = query(&format!(
            r"\StringFileInfo\{language:04x}{code_page:04x}\FileDescription"
        ))?;
        // SAFETY: the value is `units` UTF-16 units inside `block`.
        let bytes = unsafe { std::slice::from_raw_parts(text, units as usize * 2) };
        let text: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16_lossy(&text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

pub(super) fn state(window: WindowId) -> Result<WindowState> {
    let window = hwnd(window)?;
    // SAFETY: a valid window handle.
    let (maximized, minimized) =
        unsafe { (IsZoomed(window).as_bool(), IsIconic(window).as_bool()) };
    Ok(WindowState {
        frame: visible_frame(window)?,
        maximized,
        fullscreen: false,
        minimized,
    })
}

/// The window rectangle, which includes the invisible resize borders of Windows 10 and
/// later.
fn window_rect(window: HWND) -> Result<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` outlives the call.
    unsafe { GetWindowRect(window, &raw mut rect) }
        .map_err(|err| Error::os("GetWindowRect", err))?;
    Ok(rect)
}

/// What the user sees of the window: the extended frame bounds, without the invisible
/// borders.
fn visible_frame(window: HWND) -> Result<Rect> {
    let mut bounds = RECT::default();
    // SAFETY: `bounds` is a RECT, the attribute's documented type, and outlives the call.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut bounds).cast(),
            u32::try_from(size_of::<RECT>()).unwrap_or(16),
        )
    };
    let rect = if read.is_ok() {
        bounds
    } else {
        window_rect(window)?
    };
    Ok(Rect::from_edges(
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
    ))
}

pub(super) fn set_frame(window: WindowId, frame: Rect) -> Result<()> {
    let window = hwnd(window)?;
    // SAFETY: a valid window handle.
    if unsafe { IsZoomed(window).as_bool() || IsIconic(window).as_bool() } {
        // A maximized window ignores moves until it is restored.
        // SAFETY: a valid window handle.
        let _ = unsafe { ShowWindow(window, SW_RESTORE) };
    }
    // The invisible borders differ between windows and with the DPI of the display, so they
    // are measured now: the window rectangle minus what is visible of it.
    let outer = window_rect(window)?;
    let visible = visible_frame(window)?;
    let (left, top) = (visible.x - outer.left, visible.y - outer.top);
    let (right, bottom) = (
        outer.right - visible.right(),
        outer.bottom - visible.bottom(),
    );
    // SAFETY: a valid window handle; no z-order change and no activation.
    unsafe {
        SetWindowPos(
            window,
            None,
            frame.x - left,
            frame.y - top,
            frame.width + left + right,
            frame.height + top + bottom,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    }
    .map_err(|err| Error::os("SetWindowPos", err))
}

pub(super) fn displays() -> Result<Vec<Display>> {
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the `Vec` below, alive during the enumeration.
        let list = unsafe { &mut *(list.0 as *mut Vec<(bool, Display)>) };
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(40),
            ..MONITORINFO::default()
        };
        // SAFETY: `info` has its size set and outlives the call.
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
            let rect = |r: RECT| Rect::from_edges(r.left, r.top, r.right, r.bottom);
            list.push((
                info.dwFlags & MONITORINFOF_PRIMARY != 0,
                Display {
                    frame: rect(info.rcMonitor),
                    work_area: rect(info.rcWork),
                },
            ));
        }
        TRUE
    }
    let mut monitors: Vec<(bool, Display)> = Vec::new();
    // SAFETY: the callback only runs during the call and gets a pointer to `monitors`.
    let listed = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(std::ptr::from_mut(&mut monitors) as isize),
        )
    };
    if !listed.as_bool() {
        return Err(Error::os(
            "EnumDisplayMonitors",
            "could not list the displays",
        ));
    }
    monitors.sort_by_key(|(primary, _)| !primary);
    Ok(monitors.into_iter().map(|(_, display)| display).collect())
}

pub(super) fn minimize(window: WindowId) -> Result<()> {
    let window = hwnd(window)?;
    // SAFETY: a valid window handle.
    let _ = unsafe { ShowWindow(window, SW_MINIMIZE) };
    Ok(())
}

pub(super) fn toggle_fullscreen(_window: WindowId) -> Result<()> {
    Err(Error::unsupported(
        "Windows has no full screen mode that applications share",
    ))
}

pub(super) fn close(window: WindowId) -> Result<()> {
    post_close(hwnd(window)?)
}

fn post_close(window: HWND) -> Result<()> {
    // SAFETY: posting a message to a window has no memory preconditions.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(|err| Error::os("PostMessageW", err))
}

pub(super) fn focus(window: WindowId) -> Result<()> {
    let window = hwnd(window)?;
    // SAFETY: valid window handles and thread IDs; the input of the two threads is attached
    // only for the duration of the activation and detached again.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        // Windows lets the thread that has the foreground hand it on. Sharing its input
        // state makes this thread count as such a thread.
        let foreground = GetForegroundWindow();
        let current = GetCurrentThreadId();
        let foreground_thread = if foreground.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let attached = foreground_thread != 0
            && foreground_thread != current
            && AttachThreadInput(current, foreground_thread, true).as_bool();
        let _ = BringWindowToTop(window);
        let focused = SetForegroundWindow(window).as_bool();
        if attached {
            let _ = AttachThreadInput(current, foreground_thread, false);
        }
        if !focused && GetForegroundWindow() != window {
            return Err(Error::os(
                "SetForegroundWindow",
                "Windows did not let the window come to the front",
            ));
        }
    }
    Ok(())
}

pub(super) fn quit_app(window: WindowId) -> Result<()> {
    let window = hwnd(window)?;
    let app = window_app(window);
    let Some(pid) = app.pid else {
        return post_close(window);
    };
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during the call and gets a pointer to `handles`.
    unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM(std::ptr::from_mut(&mut handles) as isize),
        )
    }
    .map_err(|err| Error::os("EnumWindows", err))?;
    for other in handles {
        if is_switchable(other) && window_app(other).pid == Some(pid) {
            post_close(other)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_guids_read_like_their_text_form() {
        // {01020304-0506-0708-090A-0B0C0D0E0F10} as stored by the registry.
        let stored = [
            0x04, 0x03, 0x02, 0x01, 0x06, 0x05, 0x08, 0x07, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
            0x0f, 0x10,
        ];
        let guid = guid_from_bytes(stored);
        assert_eq!(
            guid,
            GUID::from_u128(0x01020304_0506_0708_090a_0b0c0d0e0f10)
        );
    }
}
