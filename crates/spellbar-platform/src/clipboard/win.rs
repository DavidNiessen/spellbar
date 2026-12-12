//! Windows: the clipboard sequence number, polled, and the formats applications register to
//! keep copies out of clipboard histories.

use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{PWSTR, w};

use super::{ChangeSource, Marks, SourceApp};
use crate::{Error, Result};

/// How often to try opening the clipboard when another application holds it open.
const OPEN_ATTEMPTS: u32 = 5;
const OPEN_RETRY: Duration = Duration::from_millis(20);

struct WinSource {
    last: u32,
    /// Present on copies that must not be kept by clipboard monitors, such as passwords.
    exclude: u32,
    /// Holds a DWORD: 0 asks clipboard histories not to keep the copy.
    can_include: u32,
    /// Present on content that clipboard viewers should ignore, such as intermediate data.
    viewer_ignore: u32,
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature on every platform"
)]
pub(super) fn change_source() -> Result<Box<dyn ChangeSource>> {
    // SAFETY: plain Win32 calls with static, NUL-terminated wide strings.
    let source = unsafe {
        WinSource {
            last: GetClipboardSequenceNumber(),
            exclude: RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            can_include: RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            viewer_ignore: RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
        }
    };
    Ok(Box::new(source))
}

impl WinSource {
    fn available(format: u32) -> bool {
        // SAFETY: a query of a registered format id; 0 (registration failed) is never present.
        format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    /// Whether the copy carries `CanIncludeInClipboardHistory` with the value 0.
    fn history_disallowed(&self) -> bool {
        if !Self::available(self.can_include) {
            return false;
        }
        let Some(_open) = OpenGuard::open() else {
            // Cannot check: err on the side of privacy for a copy that asked about history.
            return true;
        };
        // SAFETY: the clipboard is open for this thread; the handle belongs to the clipboard
        // and is only read between GlobalLock and GlobalUnlock, within its reported size.
        unsafe {
            let Ok(handle) = GetClipboardData(self.can_include) else {
                return true;
            };
            let memory = HGLOBAL(handle.0);
            let data = GlobalLock(memory);
            if data.is_null() {
                return true;
            }
            let value = (GlobalSize(memory) >= 4).then(|| data.cast::<u32>().read_unaligned());
            let _ = GlobalUnlock(memory);
            value.is_none_or(|v| v == 0)
        }
    }
}

impl ChangeSource for WinSource {
    fn next_change(&mut self, timeout: Duration) -> Result<Option<Marks>> {
        std::thread::sleep(timeout);
        // SAFETY: takes no arguments and only reads a counter.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == self.last {
            return Ok(None);
        }
        self.last = sequence;
        if super::own::is_own(Some(u64::from(sequence))) {
            return Ok(Some(Marks {
                own: true,
                ..Marks::default()
            }));
        }
        Ok(Some(Marks {
            concealed: Self::available(self.exclude) || self.history_disallowed(),
            transient: Self::available(self.viewer_ignore),
            own: false,
        }))
    }
}

/// The clipboard sequence number.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature on every platform"
)]
pub(crate) fn change_count() -> Option<u64> {
    // SAFETY: takes no arguments and only reads a counter.
    Some(u64::from(unsafe { GetClipboardSequenceNumber() }))
}

/// Standard formats whose data is not global memory but a GDI or other handle:
/// `CF_BITMAP`, `CF_METAFILEPICT`, `CF_PALETTE`, `CF_ENHMETAFILE`, `CF_OWNERDISPLAY`,
/// `CF_DSPBITMAP`, `CF_DSPMETAFILEPICT` and `CF_DSPENHMETAFILE`.
const HANDLE_FORMATS: [u32; 8] = [2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8e];
/// Private (`CF_PRIVATEFIRST` to `CF_PRIVATELAST`) and GDI object formats
/// (`CF_GDIOBJFIRST` to `CF_GDIOBJLAST`), whose data can be any kind of handle.
const PRIVATE_FORMATS: std::ops::RangeInclusive<u32> = 0x200..=0x3ff;

/// Whether the data of `format` is global memory, which can be copied byte by byte.
fn is_memory_format(format: u32) -> bool {
    !HANDLE_FORMATS.contains(&format) && !PRIVATE_FORMATS.contains(&format)
}

/// Every format on the clipboard whose data is global memory: text in all its encodings,
/// HTML, RTF, device-independent bitmaps, file lists and formats that applications
/// register, the markers for private copies included. Bitmaps and metafiles held as GDI
/// handles are left out; the system derives `CF_BITMAP` from the `CF_DIB` copy again.
pub(crate) struct Snapshot {
    formats: Vec<(u32, Vec<u8>)>,
}

impl Snapshot {
    /// Copies the clipboard. Formats that the owner renders on request are rendered now.
    pub(crate) fn take() -> Result<Self> {
        let _open = OpenGuard::open().ok_or_else(clipboard_busy)?;
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            // SAFETY: the clipboard is open for this thread; 0 starts the enumeration.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            if is_memory_format(format)
                && let Some(data) = read_memory(format)
            {
                formats.push((format, data));
            }
        }
        Ok(Self { formats })
    }

    /// Replaces the clipboard's contents with the snapshot.
    pub(crate) fn restore(&self) -> Result<()> {
        let _open = OpenGuard::open().ok_or_else(clipboard_busy)?;
        // SAFETY: the clipboard is open for this thread.
        unsafe { EmptyClipboard() }.map_err(|err| Error::os("EmptyClipboard", err))?;
        for (format, data) in &self.formats {
            if let Err(err) = write_memory(*format, data) {
                log::warn!("could not restore clipboard format {format}: {err}");
            }
        }
        Ok(())
    }
}

/// `CF_UNICODETEXT`: UTF-16 text ending with a NUL.
const UNICODE_TEXT: u32 = 13;

/// Puts `text` on the clipboard, marked so that the clipboard history of Windows
/// (`CanIncludeInClipboardHistory` = 0) and other clipboard monitors
/// (`ExcludeClipboardContentFromMonitorProcessing`) do not keep it, since the previous
/// contents come back a moment later. Line breaks become CR LF, as Windows text has them.
/// For inserting text with the paste shortcut.
pub(crate) fn write_transient_text(text: &str) -> Result<()> {
    let units: Vec<u16> = super::windows_line_endings(text)
        .encode_utf16()
        .chain([0])
        .collect();
    let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_ne_bytes()).collect();
    // SAFETY: plain Win32 calls with static, NUL-terminated wide strings.
    let (can_include, exclude) = unsafe {
        (
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
        )
    };
    let _open = OpenGuard::open().ok_or_else(clipboard_busy)?;
    // SAFETY: the clipboard is open for this thread.
    unsafe { EmptyClipboard() }.map_err(|err| Error::os("EmptyClipboard", err))?;
    for (format, data) in [(can_include, &0u32.to_ne_bytes()[..]), (exclude, &[0][..])] {
        if format == 0 {
            continue;
        }
        write_memory(format, data).map_err(|err| Error::os("SetClipboardData", err))?;
    }
    write_memory(UNICODE_TEXT, &bytes).map_err(|err| Error::os("SetClipboardData", err))
}

fn clipboard_busy() -> Error {
    Error::os(
        "OpenClipboard",
        "another application holds the clipboard open",
    )
}

/// The data of a format held as global memory. The clipboard must be open.
fn read_memory(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open for this thread; the handle belongs to the clipboard and
    // is only read between GlobalLock and GlobalUnlock, within its reported size.
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        let memory = HGLOBAL(handle.0);
        let data = GlobalLock(memory);
        if data.is_null() {
            return None;
        }
        let size = GlobalSize(memory);
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// Puts `data` on the clipboard as `format`. The clipboard must be open and emptied by this
/// thread; it owns the memory once the call succeeds.
fn write_memory(format: u32, data: &[u8]) -> windows::core::Result<()> {
    // SAFETY: the memory is allocated with the size of `data` and written within it between
    // GlobalLock and GlobalUnlock; it is freed here unless the clipboard took it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast::<u8>(), data.len());
        let _ = GlobalUnlock(memory);
        if let Err(err) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(err);
        }
        Ok(())
    }
}

/// Closes the clipboard when dropped.
struct OpenGuard;

impl OpenGuard {
    fn open() -> Option<Self> {
        for _ in 0..OPEN_ATTEMPTS {
            // SAFETY: opening without an owner window is allowed for reading.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(OPEN_RETRY);
        }
        None
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard in `open`.
        let _ = unsafe { CloseClipboard() };
    }
}

pub(super) fn frontmost_app() -> Option<SourceApp> {
    // SAFETY: standard Win32 calls; the process handle is closed before returning and the
    // buffer outlives the call that fills it, with its length passed in.
    let path = unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&raw mut pid));
        if pid == 0 {
            return None;
        }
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
        String::from_utf16_lossy(&buffer[..len as usize])
    };
    let name = Path::new(&path)
        .file_stem()
        .map_or_else(|| path.clone(), |stem| stem.to_string_lossy().into_owned());
    Some(SourceApp { id: path, name })
}
