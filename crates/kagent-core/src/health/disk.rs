//! File systems for the Disk page and the disk-space alert (docs/specs/health.md section 7): `df` through a pure parser.

use serde::Serialize;

/// A disk file system: not tmpfs, not a loop mount of a snap, not a virtual one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystem {
    pub source: String,
    pub fstype: String,
    pub mount: String,
    pub size: u64,
    pub used: u64,
    pub avail: u64,
    /// `used / (used + avail)`, as `df` computes it (the reserved blocks are not free), rounded up.
    pub used_pct: u32,
}

/// The types that are a disk (or a network disk), the only ones listed.
pub const DISK_TYPES: [&str; 14] = ["ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "zfs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk", "nfs", "nfs4"];

/// The command of the collector: bytes, in the order `parse_df` reads. (`-P` and `--output` exclude each other in GNU df.)
pub const DF_ARGV: [&str; 3] = ["df", "-B1", "--output=source,fstype,size,used,avail,target"];

pub fn is_disk_type(t: &str) -> bool {
    DISK_TYPES.contains(&t) || t == "cifs"
}

/// `df -B1 --output=source,fstype,size,used,avail,target`. The mount point is the rest of the line (it may hold spaces);
/// a mount listed twice (a btrfs with subvolumes, a bind mount) is listed once, by its first mount point.
pub fn parse_df(text: &str) -> Vec<FileSystem> {
    let mut out: Vec<FileSystem> = Vec::new();
    for l in text.lines().skip(1) {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 6 {
            continue;
        }
        let (source, fstype) = (f[0], f[1]);
        let n = |i: usize| f[i].parse::<u64>().ok();
        let (Some(size), Some(used), Some(avail)) = (n(2), n(3), n(4)) else { continue };
        // A mount point with spaces: the text after the fifth column, as printed.
        let mount = l.split_whitespace().skip(5).collect::<Vec<_>>().join(" ");
        if !is_disk_type(fstype) || source.starts_with("/dev/loop") || mount.starts_with("/snap/") || size == 0 {
            continue;
        }
        if out.iter().any(|o| o.source == source && o.size == size && o.used == used) {
            continue;
        }
        let denom = used + avail;
        let used_pct = if denom == 0 { 0 } else { (used * 100).div_ceil(denom) as u32 };
        out.push(FileSystem { source: source.into(), fstype: fstype.into(), mount, size, used, avail, used_pct });
    }
    out
}

/// The rows the disk-space alert reads: (mount point, percent used).
pub fn usage_rows(fs: &[FileSystem]) -> Vec<(String, u32)> {
    fs.iter().map(|f| (f.mount.clone(), f.used_pct)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real `df -B1 --output=...` of a Kubuntu machine (ext4 root, vfat boot, tmpfs, a snap loop, an efivarfs).
    const UBUNTU: &str = "Filesystem         Type                        1B-blocks          Used        Avail Mounted on
tmpfs              tmpfs                      6733180928       8765440   6724415488 /run
/dev/nvme0n1p2     ext4                     983198846976  796482134016 144144580608 /
tmpfs              tmpfs                     33665900544      41525248  33624375296 /dev/shm
efivarfs           efivarfs                       131072         28052        97900 /sys/firmware/efi/efivars
/dev/nvme0n1p1     vfat                        535805952       6434816    529371136 /boot/efi
/dev/loop3         squashfs                    134217728     134217728            0 /snap/core22/1722
";
    /// A btrfs root with subvolumes (the same device mounted three times) and an NTFS data disk whose mount point has a space.
    const BTRFS: &str = "Filesystem      Type   1B-blocks        Used       Avail Mounted on
/dev/sda2       btrfs  500107862016 211106832384 287000000000 /
/dev/sda2       btrfs  500107862016 211106832384 287000000000 /home
/dev/sdb1       fuseblk 2000398929920 1500000000000 500398929920 /run/media/me/My Passport
";

    #[test]
    fn a_ubuntu_machine_lists_its_disks_only() {
        let fs = parse_df(UBUNTU);
        assert_eq!(fs.iter().map(|f| f.mount.as_str()).collect::<Vec<_>>(), ["/", "/boot/efi"]);
        let root = &fs[0];
        assert_eq!((root.size, root.used, root.avail, root.fstype.as_str()), (983198846976, 796482134016, 144144580608, "ext4"));
        assert_eq!(root.used_pct, 85, "df shows 85%: used / (used + avail) rounded up");
    }

    #[test]
    fn subvolumes_are_listed_once_and_a_mount_with_a_space_keeps_it() {
        let fs = parse_df(BTRFS);
        assert_eq!(fs.len(), 2);
        assert_eq!(fs[0].mount, "/");
        assert_eq!(fs[1].mount, "/run/media/me/My Passport");
        assert_eq!(fs[1].fstype, "fuseblk");
    }

    #[test]
    fn the_alert_reads_the_same_rows_the_old_df_gave() {
        // The old reading (`df -P --output=target,pcent,fstype`) was refused by df; its parser took (mount, percent) of disk types.
        let rows = usage_rows(&parse_df(UBUNTU));
        assert_eq!(rows, [("/".to_string(), 85), ("/boot/efi".to_string(), 2)]);
    }

    #[test]
    fn garbage_and_an_empty_output_give_nothing() {
        assert!(parse_df("").is_empty());
        assert!(parse_df("df: cannot read table of mounted file systems\n").is_empty());
        assert!(parse_df("Filesystem Type 1B Used Avail Mounted on\nbad ext4 x y z /\n").is_empty());
    }
}
