//! Quitting cleanly when asked by a signal (Unix): `SIGTERM` from `kill` or a service
//! manager, `SIGINT` from Ctrl+C in a terminal and `SIGHUP` when that terminal closes end the
//! app the way Quit does, so the run loop's exit work happens; above all, the hyper key gives
//! its key back (Caps Lock would otherwise stay without its meaning until the next login).
//!
//! The handler only writes a byte to a socket, which is safe in a signal handler; a thread
//! waiting on the other end asks the app to exit. A second signal while the app is exiting
//! ends it at once, as it would have without this. A signal the app was started to ignore
//! (`nohup`) stays ignored.

use std::io::Read as _;
use std::os::fd::IntoRawFd as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicI32, Ordering};

use tauri::AppHandle;

/// The signals that quit the app.
const SIGNALS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// The socket the handler writes to; `-1` until [`quit_on_signals`] set it up.
static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(_: libc::c_int) {
    let fd = WAKE.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = 1_u8;
        // SAFETY: `write` is async-signal-safe and `byte` lives through the call. The socket
        // does not block, so a full buffer (signals already waiting) drops the byte.
        unsafe { libc::write(fd, (&raw const byte).cast(), 1) };
    }
}

/// Sets the handlers up; called once, when the app starts.
pub fn quit_on_signals(app: &AppHandle) {
    let (mut reader, writer) = match UnixStream::pair() {
        Ok(pair) => pair,
        Err(error) => {
            log::warn!("signals will end Spellbar without its exit work: {error}");
            return;
        }
    };
    if let Err(error) = writer.set_nonblocking(true) {
        log::warn!("signals will end Spellbar without its exit work: {error}");
        return;
    }
    WAKE.store(writer.into_raw_fd(), Ordering::Relaxed);
    let app = app.clone();
    let waiter = std::thread::Builder::new()
        .name("quit-on-signal".into())
        .spawn(move || {
            let mut byte = [0_u8];
            if reader.read_exact(&mut byte).is_err() {
                return;
            }
            log::info!("asked to quit by a signal");
            for signal in SIGNALS {
                // SAFETY: restores the default action, which needs nothing from this process.
                unsafe { libc::signal(signal, libc::SIG_DFL) };
            }
            app.exit(0);
        });
    if let Err(error) = waiter {
        log::warn!("signals will end Spellbar without its exit work: {error}");
        return;
    }
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in SIGNALS {
        // SAFETY: `on_signal` only reads an atomic and calls `write`, both async-signal-safe.
        let before = unsafe { libc::signal(signal, handler) };
        if before == libc::SIG_IGN {
            // Started to ignore it (`nohup`): keep ignoring it.
            // SAFETY: ignoring a signal needs nothing from this process.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        } else if before == libc::SIG_ERR {
            log::warn!("cannot handle signal {signal}; it will end Spellbar without its exit work");
        }
    }
}
