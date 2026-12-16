//! Recorded and documented outputs the parsers are tested on. `RECORDED` ones are captured from
//! real machines; the others are written from the documented format and say so.

/// Recorded 2026-11-29 on the owner's Kubuntu (apt): the first rows of `coredumpctl list --json=short`.
pub const COREDUMPS_UBUNTU: &str = r#"[{"time":1794938724720503,"pid":3564,"uid":0,"gid":0,"sig":6,"corefile":"missing","exe":"/usr/bin/anydesk","size":null},{"time":1794942337867724,"pid":4878,"uid":0,"gid":0,"sig":11,"corefile":"missing","exe":"/opt/conda/bin/python3.11","size":null},{"time":1794942350295459,"pid":10510,"uid":1000,"gid":1000,"sig":6,"corefile":"missing","exe":"/usr/lib/x86_64-linux-gnu/libexec/drkonqi-coredump-launcher","size":null},{"time":1794942351239445,"pid":10528,"uid":1000,"gid":1000,"sig":6,"corefile":"present","exe":"/usr/lib/x86_64-linux-gnu/libexec/drkonqi-coredump-launcher","size":2097152}]"#;

/// Recorded on the same machine: `systemctl --failed --no-legend --plain` (the bullet is printed even in a pipe).
pub const FAILED_UBUNTU: &str = "● app-\\x2fusr\\x2fshare\\x2fkubuntu\\x2dnotification\\x2dhelper\\x2fwhoopsie\\x2dupload\\x2dall@35816c5fa13d4fd6bf3367ed9646ad3b.service loaded failed failed /usr/share/kubuntu-notification-helper/whoopsie-upload-all\n● app-\\x2fusr\\x2fshare\\x2fkubuntu\\x2dnotification\\x2dhelper\\x2fwhoopsie\\x2dupload\\x2dall@b064c5a04f054eb18d782ca6ea04b68e.service loaded failed failed /usr/share/kubuntu-notification-helper/whoopsie-upload-all\n";

/// Written from the documented format of systemd 257 (Fedora 45).
pub const FAILED_FEDORA: &str = "● NetworkManager-wait-online.service loaded failed failed Network Manager Wait Online\n● abrt-journal-core.service          loaded failed failed Creates ABRT problems from coredumpctl messages\n";

/// Written from the documented format; older systemd prints no bullet (Arch with `--plain`).
pub const FAILED_ARCH: &str = "  bluetooth.service loaded failed failed Bluetooth service\n";

pub const SHOW_SINCE: &str = "Sat 2026-11-28 10:00:00 CET\n";

pub const JOURNAL_UBUNTU: &str = "Archived and active journals take up 3.9G in the file system.\n";
pub const JOURNAL_FEDORA: &str = "Archived and active journals take up 1.5G in the file system.\n";
pub const JOURNAL_ARCH: &str = "Archived and active journals take up 512.0M in the file system.\n";

/// Written from the documented format of `docker system df --format '{{json .}}'` (Docker 27).
pub const DOCKER_DF: &str = "{\"Active\":\"4\",\"Reclaimable\":\"2.1GB (65%)\",\"Size\":\"3.2GB\",\"TotalCount\":\"9\",\"Type\":\"Images\"}\n{\"Active\":\"1\",\"Reclaimable\":\"0B (0%)\",\"Size\":\"12.29kB\",\"TotalCount\":\"3\",\"Type\":\"Containers\"}\n{\"Active\":\"2\",\"Reclaimable\":\"310.5MB (100%)\",\"Size\":\"310.5MB\",\"TotalCount\":\"5\",\"Type\":\"Local Volumes\"}\n{\"Active\":\"0\",\"Reclaimable\":\"1.8GB\",\"Size\":\"1.8GB\",\"TotalCount\":\"71\",\"Type\":\"Build Cache\"}\n";

/// Written from the documented format of `podman system df --format json` (Podman 5).
pub const PODMAN_DF: &str = "[{\"Type\":\"Images\",\"Total\":3,\"Active\":1,\"Size\":\"1.2GB\",\"Reclaimable\":\"800MB (66%)\"},{\"Type\":\"Containers\",\"Total\":1,\"Active\":0,\"Size\":\"4kB\",\"Reclaimable\":\"4kB (100%)\"},{\"Type\":\"Local Volumes\",\"Total\":2,\"Active\":2,\"Size\":\"90MB\",\"Reclaimable\":\"0B (0%)\"}]";

pub const MEMINFO: &str = "MemTotal:       32876856 kB\nMemFree:         1200000 kB\nMemAvailable:    5000000 kB\nShmem:           3319528 kB\nSwapTotal:       8388604 kB\nSwapFree:        2000000 kB\n";

pub const STATUS: &str = "Name:\tidea\nUmask:\t0022\nState:\tS (sleeping)\nVmPeak:\t 9000000 kB\nVmRSS:\t 2411236 kB\n";

pub const MAPS: &str = "55d0c0a00000-55d0c0a21000 r--p 00000000 08:01 1310725                    /usr/bin/idea\n7f3a40000000-7f3a40021000 rw-p 00000000 00:00 0 \n7f3a50000000-7f3a50400000 r--s 00000000 00:2d 4242                       /tmp/puppeteer_dev_chrome_profile-AbC123/Default/Cache/data_1 (deleted)\n";

/// The crash triage of 2026-11-28 as `coredumpctl` rows: one program (an IDE's embedded browser
/// helper) aborted 285 times in 5 bursts right after login, each dump 112 MB.
pub fn triage_json(now: i64) -> String {
    let mut rows = Vec::new();
    for burst in 0..5i64 {
        let start = now - (burst + 1) * 86_400 + 8 * 3600 - 10 * 3600;
        for i in 0..57i64 {
            let t = (start + i * 2) * 1_000_000;
            rows.push(format!("{{\"time\":{t},\"pid\":{},\"uid\":1000,\"gid\":1000,\"sig\":6,\"corefile\":\"present\",\"exe\":\"/opt/idea/jbr/lib/jcef_helper\",\"size\":117440512}}", 20_000 + burst * 100 + i));
        }
    }
    format!("[{}]", rows.join(","))
}

/// The saved session of the triage: the crash handler restored at every login.
pub const TRIAGE_SESSION: &str = "[1]\nclientId=1\nprogram=chrome_crashpad_handler\nrestartCommand[$e]=/opt/idea/jbr/lib/chrome_crashpad_handler,--monitor-self\n\n[2]\nclientId=2\nprogram=konsole\nrestartCommand=konsole\n\n[3]\nclientId=3\nprogram=chrome_crashpad_handler\nrestartCommand=/opt/idea/jbr/lib/chrome_crashpad_handler,--url=https://x\n\n[General]\ncount=3\nloginMode=restorePreviousLogout\n";

// Flatpak and snap listings. Both are written from the CLIs' documented output, NOT recorded on a machine
// ("from documentation, not recorded"): `flatpak list` prints tab-separated columns when piped, sizes as
// GLib's `g_format_size` writes them (`341.3 MB`, with a no-break space in newer GLib); `snap list --all`
// prints a header and whitespace-separated columns, `disabled` among the Notes of a superseded revision.

/// from documentation, not recorded: `flatpak list --app --columns=application,runtime,installation`.
pub const FLATPAK_APPS: &str = "org.mozilla.firefox\torg.freedesktop.Platform/x86_64/24.08\tsystem\ncom.valvesoftware.Steam\torg.freedesktop.Platform/x86_64/23.08\tuser\norg.gnome.Calculator\torg.gnome.Platform/x86_64/47\tsystem\n";

/// from documentation, not recorded: `flatpak list --runtime --columns=application,branch,size,installation`.
pub const FLATPAK_RUNTIMES: &str = "org.freedesktop.Platform\t24.08\t604.5 MB\tsystem\norg.freedesktop.Platform.GL.default\t24.08\t424.7 MB\tsystem\norg.freedesktop.Platform\t22.08\t590.1 MB\tsystem\norg.freedesktop.Platform.GL.default\t22.08\t410.0 MB\tsystem\norg.freedesktop.Platform.Locale\t22.08\t12.3 MB\tsystem\norg.freedesktop.Platform\t23.08\t599.0 MB\tuser\norg.gnome.Platform\t47\t801.2 MB\tsystem\norg.gnome.Platform\t45\t780.0 MB\tsystem\norg.gtk.Gtk3theme.Breeze\t3.22\t1.1 MB\tsystem\norg.kde.Platform\t5.15-23.08\t512 bytes\tuser\n";

/// from documentation, not recorded: `snap list --all` (core22 and firefox each have a disabled older revision).
pub const SNAP_LIST_ALL: &str = "Name      Version   Rev   Tracking       Publisher   Notes\ncore22    20240111  1122  latest/stable  canonical** base,disabled\ncore22    20240408  1380  latest/stable  canonical** base\nfirefox   125.0.1-1 4336  latest/stable  mozilla**   disabled\nfirefox   126.0-2   4379  latest/stable  mozilla**   -\nsnapd     2.62      21759 latest/stable  canonical** snapd\n";

// Old kernels. The apt sample was RECORDED on 2026-12-16 on Ubuntu 26.04 (the owner's machine, read-only):
// `dpkg-query -W -f='${db:Status-Abbrev}\t${Package}\t${Version}\t${Installed-Size}\n' 'linux-image-*' 'linux-modules-*' 'linux-headers-*'`
// with the lines of six removed kernels (6.17.0-*) left out; it keeps what makes the format hard: `rc` rows (removed, configuration
// left) and `un` rows (known, never installed) that hold no space, the common `linux-headers-<release>` without a flavour, a driver's
// module package named after its kernel, and the meta packages. The running kernel was 7.0.0-44-generic.
// Docker had no fedora or archlinux image on that machine and none was pulled (a pull is a download): the dnf and pacman samples are
// written from the tools' documented formats and marked "from documentation, not recorded".

/// recorded 2026-12-16: the dpkg-query listing above (Ubuntu 26.04).
pub const APT_KERNELS: &str = "un \tlinux-headers-3.0\t\t\nun \tlinux-headers-7.0.0-38-generic\t\t\nii \tlinux-headers-7.0.0-42\t7.0.0-42.42\t92793\nii \tlinux-headers-7.0.0-42-generic\t7.0.0-42.42\t32036\nun \tlinux-headers-7.0.0-43-generic\t\t\nii \tlinux-headers-7.0.0-44\t7.0.0-44.44\t92832\nii \tlinux-headers-7.0.0-44-generic\t7.0.0-44.44\t32064\nii \tlinux-headers-7.0.0-48\t7.0.0-48.48\t92900\nii \tlinux-headers-7.0.0-48-generic\t7.0.0-48.48\t32116\nii \tlinux-headers-generic\t7.0.0-48.48\t13\nun \tlinux-image-6.17.0-40-generic\t\t\nrc \tlinux-image-7.0.0-38-generic\t7.0.0-38.38\t16936\nii \tlinux-image-7.0.0-42-generic\t7.0.0-42.42\t16960\nrc \tlinux-image-7.0.0-43-generic\t7.0.0-43.43\t16964\nii \tlinux-image-7.0.0-44-generic\t7.0.0-44.44\t16972\nii \tlinux-image-7.0.0-48-generic\t7.0.0-48.48\t16984\nun \tlinux-image-fb-generic\t\t\nii \tlinux-image-generic\t7.0.0-48.48\t13\nun \tlinux-image-unsigned-6.17.0-40-generic\t\t\nrc \tlinux-modules-7.0.0-38-generic\t7.0.0-38.38\t163526\nii \tlinux-modules-7.0.0-42-generic\t7.0.0-42.42\t163700\nrc \tlinux-modules-7.0.0-43-generic\t7.0.0-43.43\t163733\nii \tlinux-modules-7.0.0-44-generic\t7.0.0-44.44\t163836\nii \tlinux-modules-7.0.0-48-generic\t7.0.0-48.48\t163970\nrc \tlinux-modules-nvidia-580-open-7.0.0-42-generic\t7.0.0-42.42\t25172\nii \tlinux-modules-nvidia-580-open-7.0.0-44-generic\t7.0.0-44.44+1\t25203\nii \tlinux-modules-nvidia-580-open-7.0.0-48-generic\t7.0.0-48.48\t25203\nii \tlinux-modules-nvidia-580-open-generic\t7.0.0-48.48\t22\n";

/// from documentation, not recorded: `rpm -qa --qf '%{NAME}\t%{VERSION}-%{RELEASE}.%{ARCH}\t%{SIZE}\n' 'kernel*'` on Fedora (three kernels, the
/// running one is 6.11.7-300.fc41.x86_64; `kernel-headers` and `kernel-tools` are not kernels).
pub const RPM_KERNELS: &str = "kernel-core\t6.11.4-301.fc41.x86_64\t68134912\nkernel-modules-core\t6.11.4-301.fc41.x86_64\t32460800\nkernel-modules\t6.11.4-301.fc41.x86_64\t98123776\nkernel\t6.11.4-301.fc41.x86_64\t0\nkernel-core\t6.11.7-300.fc41.x86_64\t68231168\nkernel-modules-core\t6.11.7-300.fc41.x86_64\t32469504\nkernel-modules\t6.11.7-300.fc41.x86_64\t98200576\nkernel\t6.11.7-300.fc41.x86_64\t0\nkernel-core\t6.11.9-300.fc41.x86_64\t68250112\nkernel-modules-core\t6.11.9-300.fc41.x86_64\t32469504\nkernel-modules\t6.11.9-300.fc41.x86_64\t98211840\nkernel\t6.11.9-300.fc41.x86_64\t0\nkernel-headers\t6.11.4-300.fc41.x86_64\t6897664\nkernel-tools\t6.11.9-300.fc41.x86_64\t9021440\n";
