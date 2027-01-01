//! The two constant scripts of the server check (security-checks.md sections 18.1 V3 and 18.2; security work). Nothing is formatted
//! into them: the run's token is the variable `T`, set by the one line the runner sends before. Every row runs in a subshell, its
//! output stands between two lines that hold the token, and the second one holds its exit status: 0 answered, 65 a search that could not open every folder, 78 no such thing on this
//! server, 77 the login or the server lacks what the read needs, 124 and 143 the time limit, anything else a read that failed. A row is a read; a source scan holds that.

/// Raised when a row changes; it is in the audit record.
pub const SCRIPT_VERSION: u32 = 6;

macro_rules! script {
    ($($id:literal => $command:literal),* $(,)?) => {
        pub const ROWS: &[(&str, &str)] = &[$(($id, $command)),*];
        /// `L` is `timeout 5` where the server has `timeout`.
        pub const SCRIPT: &str = concat!(
            "LC_ALL=C\nexport LC_ALL\nPATH=\"$PATH:/usr/sbin:/sbin\"\nL=''\nif command -v timeout >/dev/null 2>&1; then L='timeout 5'; fi\n",
            $("echo \"@$T b ", $id, "\"\n(\n", $command, "\n) 2>/dev/null </dev/null\ns=$?\necho\necho \"@$T e ", $id, " $s\"\n",)*
        );
    };
}

script! {
    "listen" => "command -v ss >/dev/null || exit 78\n$L ss -H -tlnup",
    "sshd-t" => "command -v sshd >/dev/null || exit 78\no=$($L sshd -T) || exit\nprintf '%s\\n' \"$o\" | grep -iE '^(permitrootlogin|passwordauthentication|permitemptypasswords|x11forwarding|protocol|kexalgorithms|ciphers|kbdinteractiveauthentication|challengeresponseauthentication|usepam) '\nexit 0",
    "sshd-files" => "[ -e /etc/ssh/sshd_config ] || exit 78\n[ -r /etc/ssh/sshd_config ] || exit 77\nset -- /etc/ssh/sshd_config\nfor f in /etc/ssh/sshd_config.d/*.conf; do\n[ -e \"$f\" ] || continue\n[ -r \"$f\" ] || exit 77\nset -- \"$@\" \"$f\"\ndone\n$L grep -iHE '^[[:space:]]*(PermitRootLogin|PasswordAuthentication|PermitEmptyPasswords|X11Forwarding|Protocol|KexAlgorithms|Ciphers|KbdInteractiveAuthentication|ChallengeResponseAuthentication|UsePAM|Match|Include)([[:space:]=]|$)' \"$@\"\n[ $? -le 1 ]",
    "apt" => "command -v apt-get >/dev/null || exit 78\no=$($L apt-get -s -o Debug::NoLocking=1 -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache= upgrade --with-new-pkgs) || exit\nprintf '%s\\n' \"$o\" | grep '^Inst '\nexit 0",
    "dnf" => "command -v dnf >/dev/null || exit 78\n$L dnf -C -q updateinfo list --security",
    "pacman" => "command -v pacman >/dev/null || exit 78\nexit 0",
    "reboot" => "[ -e /var/run/reboot-required ] && echo required\necho \"running $(uname -r)\"\necho \"newest $($L ls /lib/modules | sort -V | tail -n 1)\"\nexit 0",
    "lists" => "$L stat -c %Y /var/lib/apt/periodic/update-success-stamp /var/lib/apt/lists /var/cache/dnf /var/lib/pacman/sync\nexit 0",
    "units" => "command -v systemctl >/dev/null || exit 78\n$L systemctl --failed --no-legend --plain",
    "firewall-units" => "command -v systemctl >/dev/null || exit 78\no=$($L systemctl is-active ufw nftables firewalld)\ns=$?\ncase $s in 0|3|4) ;; *) exit $s;; esac\nprintf '%s\\n' \"$o\"",
    "ufw" => "command -v ufw >/dev/null || exit 78\no=$($L ufw status) || { s=$?; [ \"$(id -u)\" = 0 ] && exit $s; [ $s -ge 124 ] && exit $s; exit 77; }\nprintf '%s\\n' \"$o\" | head -n 1",
    "nft" => "command -v nft >/dev/null || exit 78\no=$($L nft list ruleset) || { s=$?; [ \"$(id -u)\" = 0 ] && exit $s; [ $s -ge 124 ] && exit $s; exit 77; }\nprintf '%s\\n' \"$o\" | grep -c 'hook input'\nexit 0",
    "docker" => "command -v docker >/dev/null || exit 78\n[ -e /var/run/docker.pid ] || exit 77\n$L docker -H unix:///var/run/docker.sock ps --format '{{.Names}}\\t{{.Ports}}'",
    "secrets" => "command -v stat >/dev/null || exit 77\nfor f in /etc/shadow /etc/ssh/ssh_host_*_key \"$HOME\"/.ssh/authorized_keys \"$HOME\"/.ssh/id_*; do\ncase \"$f\" in *.pub) continue;; esac\n[ -e \"$f\" ] || continue\n$L stat -L -c '%a %U %s %n' \"$f\" || exit\ndone\nexit 0",
    "nginx-keys" => "command -v stat >/dev/null || exit 77\ncommand -v find >/dev/null || exit 77\n[ -d /etc/nginx ] || exit 78\no=$($L find /etc/nginx -maxdepth 3 -name '*.key' -exec stat -L -c '%a %U %s %n' '{}' ';')\ns=$?\nprintf '%s\\n' \"$o\" | head -n 200\n[ $s != 1 ] || exit 65\nexit $s",
    "envs" => "command -v stat >/dev/null || exit 77\ncommand -v find >/dev/null || exit 77\nset --\nfor d in /srv /opt /var/www; do\n[ ! -d \"$d\" ] || set -- \"$@\" \"$d\"\ndone\n[ $# -gt 0 ] || exit 0\no=$($L find \"$@\" -maxdepth 3 -name .env -exec stat -L -c '%a %U %s %n' '{}' ';')\ns=$?\nprintf '%s\\n' \"$o\" | head -n 200\n[ $s != 1 ] || exit 65\nexit $s",
    "disk" => "$L df -P",
    "key-count" => "f=\"$HOME/.ssh/authorized_keys\"\n[ -e \"$f\" ] || exit 78\n[ -r \"$f\" ] || exit 77\n$L grep -cvE '^[[:space:]]*(#|$)' \"$f\"\n[ $? -le 1 ]",
    "journal-size" => "command -v journalctl >/dev/null || exit 78\n$L journalctl --disk-usage",
    "journal-first" => "command -v journalctl >/dev/null || exit 78\n$L journalctl --system -q --no-pager -o short-iso | head -n 1 | cut -c1-10",
    "logs" => "command -v stat >/dev/null || exit 77\nfor f in /var/log/auth.log* /var/log/secure* /var/log/nginx/access.log*; do\n[ -e \"$f\" ] || continue\n$L stat -c '%s %Y %n' \"$f\" || exit\ndone\nexit 0",
    "sites" => "command -v stat >/dev/null || exit 77\n[ -d /etc/nginx ] || exit 78\nfor f in /etc/nginx/sites-enabled/* /etc/nginx/conf.d/*.conf; do\n[ -e \"$f\" ] || continue\n$L stat -L -c '%a %U %s %n' \"$f\" || exit\ndone\nexit 0",
}

/// The proof of section 18.2: a bounded read of the one fixed path.
pub const PROOF_SCRIPT: &str = "head -c 200 -- \"$HOME/.kagent-check\"\n";
