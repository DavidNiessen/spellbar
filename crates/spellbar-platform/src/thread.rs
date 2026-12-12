//! Threads that do background work, such as crawling folders for the file index.

/// Lowers the calling thread's CPU and disk priority, so long background work never competes
/// with what the user is doing. Best effort: failures are logged and ignored.
///
/// - Linux: a nice value of 10 for the thread and the idle I/O scheduling class.
/// - macOS: the utility quality-of-service class, which also throttles disk access.
/// - Windows: background processing mode (`THREAD_MODE_BACKGROUND_BEGIN`), which lowers CPU,
///   I/O and memory priority.
pub fn lower_current_thread_priority() {
    if let Err(err) = lower() {
        log::debug!("cannot lower the priority of this thread: {err}");
    }
}

#[cfg(target_os = "linux")]
fn lower() -> std::io::Result<()> {
    /// `IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT`, see `ioprio_set(2)`.
    const IOPRIO_IDLE: libc::c_long = 3 << 13;
    const IOPRIO_WHO_PROCESS: libc::c_long = 1;
    // SAFETY: gettid has no preconditions.
    let tid = unsafe { libc::gettid() };
    let id = libc::id_t::try_from(tid).map_err(|_| std::io::ErrorKind::InvalidData)?;
    // SAFETY: on Linux a thread ID names just that thread for both calls.
    unsafe {
        if libc::setpriority(libc::PRIO_PROCESS, id, 10) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::syscall(
            libc::SYS_ioprio_set,
            IOPRIO_WHO_PROCESS,
            libc::c_long::from(tid),
            IOPRIO_IDLE,
        ) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn lower() -> std::io::Result<()> {
    // SAFETY: changes only the calling thread's own class.
    let result =
        unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(result))
    }
}

#[cfg(windows)]
fn lower() -> std::io::Result<()> {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    // SAFETY: the pseudo handle of the current thread is always valid.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) }
        .map_err(|err| std::io::Error::other(err.message()))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[allow(clippy::unnecessary_wraps, reason = "same signature on every platform")]
fn lower() -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn lowering_the_priority_never_fails_loudly() {
        std::thread::spawn(super::lower_current_thread_priority)
            .join()
            .expect("thread");
    }
}
