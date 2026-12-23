//! Test helper: tells OUR listening socket from a stranger's on the same port number. A test that connects to the port cannot: when the
//! listener lets go of its ephemeral port, another test in the same process may bind and get that very number. The socket's inode is
//! unique while the socket lives, so "closed" here means: no descriptor of this process still holds the socket we saw listening.

/// The inode of the socket listening on `127.0.0.1:<port>` now (panics when there is none: the attempt must be up).
pub(crate) fn listening_inode(port: u16) -> u64 {
    let table = std::fs::read_to_string("/proc/net/tcp").expect("/proc/net/tcp");
    let local = format!("0100007F:{port:04X}");
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() > 9 && c[1] == local && c[3] == "0A").then(|| c[9].parse::<u64>().ok()).flatten()
        })
        .next()
        .unwrap_or_else(|| panic!("nothing listens on 127.0.0.1:{port}"))
}

/// Does this process still hold the socket with this inode?
pub(crate) fn held(inode: u64) -> bool {
    let want = format!("socket:[{inode}]");
    std::fs::read_dir("/proc/self/fd")
        .expect("/proc/self/fd")
        .flatten()
        .any(|e| std::fs::read_link(e.path()).is_ok_and(|t| t.to_string_lossy() == want))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_listener_is_found_and_a_dropped_one_is_not() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let inode = listening_inode(l.local_addr().unwrap().port());
        assert!(held(inode));
        drop(l);
        assert!(!held(inode));
    }
}
