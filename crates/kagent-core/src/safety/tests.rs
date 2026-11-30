use super::*;

#[test]
fn destructive_commands() {
    for c in ["reboot", "sudo systemctl reboot", "shutdown -h now", "rm -rf build", "cd /tmp && rm x", "find . -name '*.o' -delete", "mkfs.ext4 /dev/sdb1", "dd if=/dev/zero of=/dev/sda", "pkill firefox", "kill -9 1234", "git reset --hard HEAD~1", "echo x > /etc/hosts", "apt remove htop"] {
        assert!(looks_destructive(c), "{c}");
    }
    for c in ["ls -la", "cat /etc/hosts", "git status", "journalctl -b", "echo hello", "grep -r remove .", "systemctl status ssh", "ps aux | grep kill-switch"] {
        assert!(!looks_destructive(c), "{c}");
    }
}

#[test]
fn a_redirect_to_dev_null_or_a_duplication_is_not_destructive() {
    // The owner's report: 11 cards in `full` for commands like these (tools.md section 5).
    for c in [
        "du -sh /var/* 2>/dev/null | sort -rh | head",
        "cmd >/dev/null 2>&1",
        "cmd > /dev/null",
        "grep x /proc/1/status 2> /dev/null",
        "cmd &>/dev/null",
        "cmd &>> /dev/null",
        "cmd 2>/dev/null || other",
        "for pid in $(ls /proc | grep -E '^[0-9]+$'); do cat /proc/$pid/status 2>/dev/null; done",
        "echo \"a > /b\"",
        "echo 'a > /b'",
        "echo a \\> /b",
        "ls # > /etc/hosts",
        "grep -h \"^Swap:\" /proc/[0-9]*/status 2>/dev/null | sed 's/x/y/'",
        "udisksctl status -b /dev/sda1 2>/dev/null || lsblk",
        "x >/dev/stdout 2>/dev/stderr",
        "x > /dev/tty",
        "x 2>/dev/fd/1",
        "x >\"/dev/null\"",
        "x >&2",
        "x 1>&-",
        "ls > f",
        "x >> rel/log",
        "cat <<'EOF'\nhello > /dev/null\nEOF",
        "diff <(ls a) <(ls b) 2>/dev/null",
    ] {
        assert!(!looks_destructive(c), "must not be destructive: {c}");
    }
}

#[test]
fn a_redirect_to_a_file_stays_destructive() {
    for c in [
        "echo x > /etc/hosts",
        "cat a >/etc/fstab",
        "x 2>/dev/null > /etc/hosts",
        "x > /dev/sda",
        "x >/dev/null; y > /home/u/file",
        "x >| /etc/passwd",
        "x >> /etc/hosts",
        "x &> /var/log/x",
        "x 2> /tmp/err",
        "x <> /etc/hosts",
        "x >& /etc/hosts",
        "x > $TARGET",
        "x > \"$f\"",
        "x > ${f}",
        "x > $(echo /etc/hosts)",
        "x > `echo f`",
        "x > /dev/null/../../etc/hosts",
        "x >/dev/nullx",
        "x > /dev/fd/1x",
        "x >'/etc/hosts'",
        "ls > /tmp/f",
        "echo $(cat a > /etc/x)",
        "echo \"$(cat a > /etc/x)\"",
        "echo `cat a > /etc/x`",
        "bash -c 'echo x > /etc/hosts'",
        "sh -lc \"echo x >> /etc/hosts\"",
        "find . -exec sh -c 'cat {} > /etc/x' \\;",
        "eval \"echo x > /etc/hosts\"",
        "(echo x > /etc/hosts)",
        "a && { b > /etc/hosts; }",
        "cat <<EOF > /etc/hosts\nx\nEOF",
        "bash <<EOF\necho x > /etc/hosts\nEOF",
    ] {
        assert!(looks_destructive(c), "must stay destructive: {c}");
    }
}

#[test]
fn an_odd_construct_with_a_redirect_is_destructive() {
    // Fail closed (tools.md section 5): what the scanner cannot read surely asks.
    for c in [
        "tee >(cat) < a",
        "grep x <<< \"$v\" 2>/dev/null",
        "eval $cmd >/dev/null",
        "echo 'unclosed >/dev/null",
        "echo \"unclosed >/dev/null",
        "echo $(unclosed >/dev/null",
        "echo `unclosed >/dev/null",
        "x >",
    ] {
        assert!(looks_destructive(c), "odd, must be destructive: {c}");
    }
    // The same constructs without any `>` are not destructive by themselves.
    for c in ["grep x <<< \"$v\"", "eval \"$(ssh-agent -s)\""] {
        assert!(!looks_destructive(c), "{c}");
    }
}
