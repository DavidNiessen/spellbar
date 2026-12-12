//! Signals to processes (Linux, macOS).

use crate::{Error, Result};

/// Sends `SIGTERM`, or `SIGKILL` when `force`.
pub(super) fn signal(pid: u32, force: bool) -> Result<()> {
    let target =
        libc::pid_t::try_from(pid).map_err(|_| Error::Unsupported(format!("process ID {pid}")))?;
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: `kill` takes plain integers and has no memory effects on this process.
    if unsafe { libc::kill(target, signal) } == 0 {
        return Ok(());
    }
    Err(Error::Os {
        api: "kill",
        message: std::io::Error::last_os_error().to_string(),
    })
}
