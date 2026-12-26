//! Unit tests of the kernel tools (moved from kernel.rs).

use super::*;


#[test]
fn taint_decode() {
    assert!(decode_taint(0).is_empty());
    let flags = decode_taint((1 << 12) | 1);
    assert_eq!(flags[0].0, 'P');
    assert_eq!(flags[1].0, 'O');
    assert!(flags[1].1.contains("out-of-tree"));
}

#[test]
fn sysctl_key_validation() {
    assert!(valid_sysctl_key("vm.swappiness"));
    assert!(valid_sysctl_key("net.ipv4.tcp_rmem"));
    assert!(!valid_sysctl_key("../etc/passwd"));
    assert!(!valid_sysctl_key("vm"));
    assert!(!valid_sysctl_key("vm swappiness"));
}
