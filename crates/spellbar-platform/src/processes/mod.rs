//! Running processes: CPU and memory use, listening ports, quitting and force quitting
//! (APP-5).
//!
//! | Platform | Processes | Quit | Force quit | Listening ports |
//! | --- | --- | --- | --- | --- |
//! | macOS | `sysinfo` (libproc) | `SIGTERM` | `SIGKILL` | `lsof -iTCP -sTCP:LISTEN` |
//! | Windows | `sysinfo` (Toolhelp, NT queries) | `WM_CLOSE` to the process's windows | `TerminateProcess` | `netstat -ano` |
//! | Linux | `sysinfo` (`/proc`) | `SIGTERM` | `SIGKILL` | `/proc/net/tcp{,6}` and `/proc/<pid>/fd` |
//!
//! A [`Sampler`] keeps the previous reading so that CPU use is measured between two samples;
//! the first sample reports none. Only processes the user may inspect report ports: the
//! system's own services usually do not.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::{Error, Result};

mod ports;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(windows)]
mod win;

pub use ports::Listener;

/// One running process.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessInfo {
    /// The process ID.
    pub pid: u32,
    /// The process that started it, if it still runs.
    pub parent: Option<u32>,
    /// The process name, usually the executable's file name.
    pub name: String,
    /// The executable, where the system tells.
    pub exe: Option<PathBuf>,
    /// The command line, where the system tells.
    pub command: Vec<String>,
    /// CPU use since the previous sample, in percent of one core (a busy process on four
    /// cores may show 400).
    pub cpu: f32,
    /// Resident memory, in bytes.
    pub memory: u64,
    /// When it started, in seconds since the Unix epoch.
    pub started: u64,
}

/// Samples the running processes.
pub struct Sampler {
    /// `None` until the first sample, and when the system cannot be read.
    system: Option<sysinfo::System>,
}

impl std::fmt::Debug for Sampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampler").finish_non_exhaustive()
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    /// A sampler that has not read anything yet.
    pub fn new() -> Self {
        Self { system: None }
    }

    /// Reads every process. CPU use is measured since the previous call; the first call
    /// reports 0 for all.
    ///
    /// # Errors
    ///
    /// When the system's process table cannot be read at all.
    pub fn sample(&mut self) -> Result<Vec<ProcessInfo>> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};

        if self.system.is_none() {
            self.system = Some(sysinfo::System::new().map_err(|error| Error::Os {
                api: "process table",
                message: error.to_string(),
            })?);
        }
        let Some(system) = self.system.as_mut() else {
            return Ok(Vec::new());
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
        Ok(system
            .processes()
            .values()
            // Threads are listed as processes on Linux; they are part of their process.
            .filter(|process| process.thread_kind().is_none())
            .map(|process| ProcessInfo {
                pid: process.pid().as_u32(),
                parent: process.parent().map(sysinfo::Pid::as_u32),
                name: full_name(&process.name().to_string_lossy(), process.exe()),
                exe: process.exe().map(std::path::Path::to_path_buf),
                command: process
                    .cmd()
                    .iter()
                    .map(|part| part.to_string_lossy().into_owned())
                    .collect(),
                cpu: process.cpu_usage(),
                memory: process.memory(),
                started: process.start_time(),
            })
            .collect())
    }
}

/// How busy the computer is: CPU use over all cores and memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemLoad {
    /// CPU use since the previous sample, in percent of all cores together (0 to 100).
    pub cpu: f32,
    /// Memory in use, in bytes.
    pub memory_used: u64,
    /// All memory, in bytes.
    pub memory_total: u64,
}

/// Samples the computer's CPU and memory use.
#[derive(Default)]
pub struct LoadSampler {
    /// `None` until the first sample, and when the system cannot be read.
    system: Option<sysinfo::System>,
}

impl std::fmt::Debug for LoadSampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadSampler").finish_non_exhaustive()
    }
}

impl LoadSampler {
    /// Reads CPU and memory use. CPU use is measured since the previous call; the first call
    /// reports 0.
    ///
    /// # Errors
    ///
    /// When the system cannot be read at all.
    pub fn sample(&mut self) -> Result<SystemLoad> {
        if self.system.is_none() {
            self.system = Some(sysinfo::System::new().map_err(|error| Error::Os {
                api: "system load",
                message: error.to_string(),
            })?);
        }
        let Some(system) = self.system.as_mut() else {
            return Err(Error::unsupported("system load"));
        };
        system.refresh_cpu_usage();
        system.refresh_memory();
        Ok(SystemLoad {
            cpu: system.global_cpu_usage().clamp(0.0, 100.0),
            memory_used: system.used_memory(),
            memory_total: system.total_memory(),
        })
    }
}

/// How much the computer sends and receives over its network interfaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetworkThroughput {
    /// Bytes received per second since the previous sample.
    pub received_per_second: f64,
    /// Bytes sent per second since the previous sample.
    pub transmitted_per_second: f64,
    /// Bytes received since the system started, over all interfaces but loopback.
    pub received_total: u64,
    /// Bytes sent since the system started, over all interfaces but loopback.
    pub transmitted_total: u64,
}

/// Samples the network throughput over all interfaces but loopback.
#[derive(Default)]
pub struct NetworkSampler {
    /// `None` until the first sample, and when the interfaces cannot be read.
    networks: Option<sysinfo::Networks>,
    /// The totals and the time of the previous sample.
    previous: Option<(u64, u64, std::time::Instant)>,
}

impl std::fmt::Debug for NetworkSampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkSampler").finish_non_exhaustive()
    }
}

impl NetworkSampler {
    /// Reads the network throughput. Rates are measured since the previous call; the first
    /// call reports 0.
    ///
    /// # Errors
    ///
    /// When the network interfaces cannot be read at all.
    pub fn sample(&mut self) -> Result<NetworkThroughput> {
        let networks = match &mut self.networks {
            Some(networks) => {
                networks.refresh(true);
                networks
            }
            None => self
                .networks
                .insert(
                    sysinfo::Networks::new_with_refreshed_list().map_err(|error| Error::Os {
                        api: "network interfaces",
                        message: error.to_string(),
                    })?,
                ),
        };
        let (received, transmitted) = networks
            .iter()
            .filter(|(name, _)| !is_loopback(&name.to_string_lossy()))
            .fold((0_u64, 0_u64), |(received, transmitted), (_, data)| {
                (
                    received.saturating_add(data.total_received()),
                    transmitted.saturating_add(data.total_transmitted()),
                )
            });
        let now = std::time::Instant::now();
        let (received_per_second, transmitted_per_second) = match self.previous {
            Some((last_received, last_transmitted, at)) => {
                let seconds = now.duration_since(at).as_secs_f64();
                if seconds > 0.0 {
                    (
                        rate(received.saturating_sub(last_received), seconds),
                        rate(transmitted.saturating_sub(last_transmitted), seconds),
                    )
                } else {
                    (0.0, 0.0)
                }
            }
            None => (0.0, 0.0),
        };
        self.previous = Some((received, transmitted, now));
        Ok(NetworkThroughput {
            received_per_second,
            transmitted_per_second,
            received_total: received,
            transmitted_total: transmitted,
        })
    }
}

/// Bytes per second.
#[expect(
    clippy::cast_precision_loss,
    reason = "byte counts far below 2^52 per sample"
)]
fn rate(bytes: u64, seconds: f64) -> f64 {
    bytes as f64 / seconds
}

/// Whether an interface only talks to the computer itself.
fn is_loopback(name: &str) -> bool {
    name == "lo" || name.starts_with("lo0") || name.to_ascii_lowercase().contains("loopback")
}

/// The longest name Linux keeps for a process; longer names are cut to it.
const LINUX_NAME_LENGTH: usize = 15;

/// `name`, or the executable's file name where Linux cut the name short.
fn full_name(name: &str, exe: Option<&std::path::Path>) -> String {
    let file_name = exe
        .and_then(std::path::Path::file_name)
        .map(|file| file.to_string_lossy());
    match file_name {
        Some(file) if name.len() == LINUX_NAME_LENGTH && file.starts_with(name) => {
            file.into_owned()
        }
        _ => name.to_owned(),
    }
}

/// Asks a process to quit, the way closing it would: it may save its work or refuse.
///
/// # Errors
///
/// Fails when the process does not exist (any more) or belongs to another user.
pub fn quit(pid: u32) -> Result<()> {
    check(pid)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return unix::signal(pid, false);
    #[cfg(windows)]
    return win::close_windows(pid);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    Err(Error::unsupported("quitting processes"))
}

/// Ends a process at once, losing what it did not save.
///
/// # Errors
///
/// Fails when the process does not exist (any more) or belongs to another user.
pub fn force_quit(pid: u32) -> Result<()> {
    check(pid)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return unix::signal(pid, true);
    #[cfg(windows)]
    return win::terminate(pid);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    Err(Error::unsupported("force quitting processes"))
}

/// Refuses Spellbar itself and the system's first process.
fn check(pid: u32) -> Result<()> {
    if pid == 0 || pid == std::process::id() {
        return Err(Error::Unsupported(format!("ending process {pid}")));
    }
    Ok(())
}

/// The TCP ports processes listen on, by process ID, each list sorted.
///
/// This reads every socket of the user's processes; call it from a background thread, and
/// not more often than every few seconds.
///
/// # Errors
///
/// Fails when the system's socket table cannot be read.
pub fn listening_ports() -> Result<BTreeMap<u32, Vec<Listener>>> {
    ports::listening()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{NetworkSampler, full_name, is_loopback, rate};

    #[test]
    fn restores_names_linux_cut_short() {
        let exe = Path::new("/usr/lib/webkit/WebKitWebProcess");
        assert_eq!(full_name("WebKitWebProces", Some(exe)), "WebKitWebProcess");
        assert_eq!(full_name("bash", Some(Path::new("/usr/bin/bash"))), "bash");
        // A process may rename itself; then its name stands.
        assert_eq!(full_name("WebKitNetworkPr", Some(exe)), "WebKitNetworkPr");
        assert_eq!(full_name("kworker/0:1", None), "kworker/0:1");
    }

    #[test]
    fn loopback_interfaces_do_not_count() {
        assert!(is_loopback("lo"));
        assert!(is_loopback("lo0"));
        assert!(is_loopback("Loopback Pseudo-Interface 1"));
        assert!(!is_loopback("eth0"));
        assert!(!is_loopback("wlan0"));
        assert!(!is_loopback("en0"));
    }

    #[test]
    fn rates_are_bytes_per_second() {
        assert!((rate(2048, 2.0) - 1024.0).abs() < f64::EPSILON);
        assert!(rate(0, 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn the_first_network_sample_reports_no_rate() {
        let mut sampler = NetworkSampler::default();
        let Ok(first) = sampler.sample() else {
            return; // No network interfaces to read here.
        };
        assert!(first.received_per_second.abs() < f64::EPSILON);
        assert!(first.transmitted_per_second.abs() < f64::EPSILON);
        let second = sampler.sample().expect("interfaces read once read again");
        assert!(second.received_total >= first.received_total);
        assert!(second.received_per_second >= 0.0);
    }
}
