//! Listening TCP sockets and the processes that own them.

use std::collections::BTreeMap;

use crate::Result;

/// A TCP port a process listens on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Listener {
    /// The port.
    pub port: u16,
    /// The address it listens on: `0.0.0.0` or `::` for every one, `127.0.0.1` or `::1`
    /// for this computer only.
    pub address: String,
}

/// Every listening socket, by owning process, sorted and without repeats.
pub(super) fn listening() -> Result<BTreeMap<u32, Vec<Listener>>> {
    let found = system()?;
    Ok(collect(found))
}

fn collect(found: Vec<(u32, Listener)>) -> BTreeMap<u32, Vec<Listener>> {
    let mut by_pid: BTreeMap<u32, Vec<Listener>> = BTreeMap::new();
    for (pid, listener) in found {
        by_pid.entry(pid).or_default().push(listener);
    }
    for listeners in by_pid.values_mut() {
        listeners.sort();
        listeners.dedup();
    }
    by_pid
}

#[cfg(target_os = "linux")]
fn system() -> Result<Vec<(u32, Listener)>> {
    use std::collections::HashMap;

    let mut sockets: HashMap<u64, Listener> = HashMap::new();
    for (table, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
        match std::fs::read_to_string(table) {
            Ok(text) => sockets.extend(parse_proc_net(&text, v6)),
            // No IPv6 in this kernel.
            Err(_) if v6 => {}
            Err(error) => return Err(crate::Error::io(table, error)),
        }
    }
    let mut found = Vec::new();
    if sockets.is_empty() {
        return Ok(found);
    }
    let processes = std::fs::read_dir("/proc").map_err(|error| crate::Error::io("/proc", error))?;
    for entry in processes.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        // Other users' processes cannot be read; they are left out.
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            if let Some(listener) = target
                .to_str()
                .and_then(socket_inode)
                .and_then(|inode| sockets.get(&inode))
            {
                found.push((pid, listener.clone()));
            }
        }
    }
    Ok(found)
}

#[cfg(target_os = "macos")]
fn system() -> Result<Vec<(u32, Listener)>> {
    let output = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"])
        .output()
        .map_err(|error| crate::Error::launch("lsof", error))?;
    // lsof exits with 1 when nothing listens.
    Ok(parse_lsof(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(windows)]
fn system() -> Result<Vec<(u32, Listener)>> {
    use std::os::windows::process::CommandExt;

    /// Do not flash a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCP"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| crate::Error::launch("netstat", error))?;
    let mut found = parse_netstat(&String::from_utf8_lossy(&output.stdout));
    let output = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCPv6"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| crate::Error::launch("netstat", error))?;
    found.extend(parse_netstat(&String::from_utf8_lossy(&output.stdout)));
    Ok(found)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn system() -> Result<Vec<(u32, Listener)>> {
    Err(crate::Error::unsupported("listing listening ports"))
}

/// The listening sockets of a `/proc/net/tcp` or `tcp6` table, by inode.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_net(text: &str, v6: bool) -> Vec<(u64, Listener)> {
    /// `TCP_LISTEN` in the kernel's state numbering.
    const LISTEN: &str = "0A";
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(3) != Some(&LISTEN) {
                return None;
            }
            let (address, port) = fields.get(1)?.split_once(':')?;
            let port = u16::from_str_radix(port, 16).ok()?;
            let address = if v6 {
                hex_ipv6(address)?
            } else {
                hex_ipv4(address)?
            };
            let inode = fields.get(9)?.parse().ok()?;
            Some((inode, Listener { port, address }))
        })
        .collect()
}

/// An IPv4 address as the kernel prints it: one 32-bit number in host byte order (little
/// endian on every platform Spellbar runs on).
#[cfg(any(target_os = "linux", test))]
fn hex_ipv4(hex: &str) -> Option<String> {
    let number = u32::from_str_radix(hex, 16).ok()?;
    Some(std::net::Ipv4Addr::from(number.to_le_bytes()).to_string())
}

/// An IPv6 address as the kernel prints it: four 32-bit words in host byte order.
#[cfg(any(target_os = "linux", test))]
fn hex_ipv6(hex: &str) -> Option<String> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (word, chunk) in bytes.chunks_mut(4).enumerate() {
        let number = u32::from_str_radix(hex.get(word * 8..word * 8 + 8)?, 16).ok()?;
        chunk.copy_from_slice(&number.to_le_bytes());
    }
    Some(std::net::Ipv6Addr::from(bytes).to_string())
}

/// The inode of a `socket:[12345]` file descriptor link.
#[cfg(any(target_os = "linux", test))]
fn socket_inode(target: &str) -> Option<u64> {
    target
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// `lsof -F pn` output: `p<pid>` starts a process, `n<address>:<port>` names a socket.
#[cfg(any(target_os = "macos", test))]
fn parse_lsof(text: &str) -> Vec<(u32, Listener)> {
    let mut pid = None;
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse().ok();
        } else if let (Some(name), Some(pid)) = (line.strip_prefix('n'), pid)
            && let Some(listener) = split_address(name)
        {
            found.push((pid, listener));
        }
    }
    found
}

/// `netstat -ano` rows of TCP sockets that listen: no remote port.
#[cfg(any(windows, test))]
fn parse_netstat(text: &str) -> Vec<(u32, Listener)> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // Proto, local address, foreign address, state, PID. The state is translated in
            // some languages, so a listening socket is told by its foreign port, 0.
            let [proto, local, foreign, _state, pid] = fields.as_slice() else {
                return None;
            };
            if !proto.eq_ignore_ascii_case("TCP") || !foreign.ends_with(":0") {
                return None;
            }
            Some((pid.parse().ok()?, split_address(local)?))
        })
        .collect()
}

/// `127.0.0.1:8080`, `*:3000` or `[::1]:5432`.
#[cfg(any(target_os = "macos", windows, test))]
fn split_address(text: &str) -> Option<Listener> {
    let (address, port) = text.rsplit_once(':')?;
    let port = port.parse().ok()?;
    let address = address.trim_start_matches('[').trim_end_matches(']');
    let address = match address {
        "*" => "0.0.0.0",
        other => other,
    };
    Some(Listener {
        port,
        address: address.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(port: u16, address: &str) -> Listener {
        Listener {
            port,
            address: address.into(),
        }
    }

    #[test]
    fn reads_the_kernel_tables() {
        let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000000000000000 100 0 0 10 0
   1: 0100007F:0CEA 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4243 1 0000000000000000 100 0 0 10 0
   2: 0100007F:A0B2 0100007F:1F90 01 00000000:00000000 00:00000000 00000000  1000        0 4244 1 0000000000000000 20 4 30 10 -1
";
        assert_eq!(
            parse_proc_net(v4, false),
            vec![
                (4242, listener(8080, "0.0.0.0")),
                (4243, listener(3306, "127.0.0.1")),
            ]
        );
        let v6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:0BB8 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 77 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000001000000:1538 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 78 1 0000000000000000 100 0 0 10 0
";
        assert_eq!(
            parse_proc_net(v6, true),
            vec![(77, listener(3000, "::")), (78, listener(5432, "::1"))]
        );
        assert_eq!(socket_inode("socket:[4242]"), Some(4242));
        assert_eq!(socket_inode("pipe:[4242]"), None);
    }

    #[test]
    fn reads_lsof_output() {
        let text = "p812\nf5\nn*:3000\nf7\nn[::1]:3000\np99\nf4\nn127.0.0.1:5432\n";
        assert_eq!(
            parse_lsof(text),
            vec![
                (812, listener(3000, "0.0.0.0")),
                (812, listener(3000, "::1")),
                (99, listener(5432, "127.0.0.1")),
            ]
        );
    }

    #[test]
    fn reads_netstat_output() {
        let text = "
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1024
  TCP    127.0.0.1:49670        127.0.0.1:49671        ESTABLISHED     5120
  TCP    [::]:445               [::]:0                 ABHÖREN         4
";
        assert_eq!(
            parse_netstat(text),
            vec![(1024, listener(135, "0.0.0.0")), (4, listener(445, "::"))]
        );
    }

    #[test]
    fn groups_by_process_without_repeats() {
        let grouped = collect(vec![
            (7, listener(80, "0.0.0.0")),
            (7, listener(22, "0.0.0.0")),
            (7, listener(80, "0.0.0.0")),
            (3, listener(53, "127.0.0.1")),
        ]);
        assert_eq!(
            grouped.get(&7),
            Some(&vec![listener(22, "0.0.0.0"), listener(80, "0.0.0.0")])
        );
        assert_eq!(grouped.len(), 2);
    }
}
