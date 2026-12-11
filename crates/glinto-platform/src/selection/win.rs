//! Windows: the selection of the focused element's UI Automation text pattern, with the copy
//! shortcut as the fallback.
//!
//! UI Automation clients should not run on a thread with windows, and a thread with a
//! single-threaded COM apartment can deadlock when the element belongs to this process. So
//! each query runs on a short-lived thread of its own in the multithreaded apartment.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_TextPatternId,
};

use windows::core::BOOL;

use super::{Fallback, copy_fallback};
use crate::{Error, Result};

/// What UI Automation says about the selection.
enum Answer {
    /// The focused element exposes its selection: this text, or nothing selected. Password
    /// fields count as nothing selected.
    Selection(Option<String>),
    /// No focused element, or one without the text pattern.
    Unknown,
}

pub(super) fn selected_text(fallback: Fallback) -> Result<Option<String>> {
    let answer = std::thread::Builder::new()
        .name("selection".into())
        .spawn(automation_selection)
        .map_err(|err| Error::os("read the selection", err))?
        .join()
        .map_err(|_| Error::os("read the selection", "UI Automation panicked"))?;
    match answer {
        Answer::Selection(text) => Ok(text),
        Answer::Unknown => match fallback {
            Fallback::Never => Ok(None),
            Fallback::CopyShortcut => copy_fallback(),
        },
    }
}

/// Asks UI Automation, on a thread that has not initialised COM yet.
fn automation_selection() -> Answer {
    // SAFETY: initialises COM on this fresh thread, which uninitialises it below after every
    // COM object of the query is gone.
    let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if initialised.is_err() {
        log::debug!("COM could not be initialised: {initialised:?}");
        return Answer::Unknown;
    }
    let answer = query().unwrap_or_else(|err| {
        log::debug!("UI Automation could not read the selection: {err}");
        Answer::Unknown
    });
    // SAFETY: pairs the successful CoInitializeEx above; the query's objects are dropped.
    unsafe { CoUninitialize() };
    answer
}

fn query() -> windows::core::Result<Answer> {
    // SAFETY: COM is initialised on this thread; every call is on a valid interface and the
    // returned objects are released when dropped.
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let element = automation.GetFocusedElement()?;
        if element.CurrentIsPassword().is_ok_and(BOOL::as_bool) {
            return Ok(Answer::Selection(None));
        }
        let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        else {
            return Ok(Answer::Unknown);
        };
        let ranges = pattern.GetSelection()?;
        let mut parts = Vec::new();
        for index in 0..ranges.Length()? {
            let text = ranges.GetElement(index)?.GetText(-1)?.to_string();
            if !text.is_empty() {
                parts.push(text);
            }
        }
        // Several ranges come from multiple selections; one per line, as copying gives them.
        let text = parts.join("\n");
        Ok(Answer::Selection((!text.is_empty()).then_some(text)))
    }
}
