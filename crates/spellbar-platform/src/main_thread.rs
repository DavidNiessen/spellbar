//! Running work on the main thread, where `AppKit` objects such as screens and the color
//! sampler live (macOS).

use std::ffi::c_void;

use objc2::MainThreadMarker;

use crate::{Error, Result};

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

/// Runs `work` on the main thread, where `AppKit` objects live, and waits for it. The main
/// thread must be running its run loop (any app's event loop does), not waiting for the
/// caller.
pub(crate) fn on_main_thread<R, F>(work: F) -> Result<R>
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
