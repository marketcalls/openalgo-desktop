use super::*;

#[cfg(unix)]
fn on(mounts: &[(&str, bool)], path: &str) -> bool {
    let mount = |(at, local): &(&str, bool)| Mount {
        at: spelled(Path::new(at)),
        local: *local,
    };
    Disks(mounts.iter().map(mount).collect()).hold(Path::new(path))
}

/// Where the tests themselves and their folders are.
#[test]
fn this_computers_own_disks_are_known() {
    let disks = Disks::now();
    for path in [
        std::env::current_exe().unwrap(),
        std::env::temp_dir(),
        dunce::canonicalize(std::env::temp_dir()).unwrap(),
    ] {
        assert!(disks.hold(&path), "{}: {disks:?}", path.display());
        let shares = [path.clone()];
        assert!(!disks.clone().and_shares(&shares).hold(&path.join("x")));
    }
    assert!(!disks.hold(Path::new("relative")));
}

/// The nearest folder above decides, and of two at one place the later.
#[cfg(unix)]
#[test]
fn what_is_mounted_from_elsewhere_is_not_of_this_computer() {
    let mounts = [
        ("/", true),
        ("/net", false),
        ("/mnt/share", false),
        ("/mnt/share/disk", true),
        ("/over", false),
        ("/over", true),
    ];
    for (path, own) in [
        ("/usr/bin/x", true),
        ("/network/x", true),
        ("/net/server/x", false),
        ("/mnt/x", true),
        ("/mnt/share/x", false),
        ("/mnt/share/disk/x", true),
        ("/over/x", true),
    ] {
        assert_eq!(on(&mounts, path), own, "{path}");
    }
    // A list that could not be read tells nothing.
    assert!(!on(&[], "/usr/bin/x"));
}

/// A name in other letters, and the data disk's own name for a folder, lead
/// to the same share.
#[cfg(target_os = "macos")]
#[test]
fn a_share_has_no_other_name() {
    let mounts = [
        ("/", true),
        ("/System/Volumes/Data", true),
        ("/System/Volumes/Data/home", false),
        ("/Volumes/Share", false),
    ];
    for path in [
        "/volumes/SHARE/x",
        "/System/Volumes/Data/Volumes/Share/x",
        "/home/x",
    ] {
        assert!(!on(&mounts, path), "{path}");
    }
    assert!(on(&mounts, "/System/Volumes/Data/Users/x"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_disk_is_told_from_what_another_computer_lends() {
    let listing = b"22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
        30 22 0:26 / /tmp rw - tmpfs tmpfs rw\n\
        40 22 0:50 / /net rw shared:9 - autofs /etc/auto.net rw\n\
        41 40 0:51 / /net/server rw shared:9 master:2 - nfs4 server:/export rw\n\
        42 22 0:52 / /mnt/my\\040share rw - cifs //server/share rw\n\
        43 22 0:53 / /home/x/remote rw - fuse.sshfs x@server:/ rw\n\
        44 22 7:1 / /snap/y ro - squashfs /dev/loop1 ro\n\
        short line\n";
    let disks = Disks(listed(listing));
    for (path, own) in [
        ("/usr/bin/x", true),
        ("/tmp/x", true),
        ("/snap/y/x", true),
        ("/net/other/x", false),
        ("/net/server/x", false),
        ("/mnt/my share/x", false),
        ("/home/x/remote/x", false),
        ("/home/x/x", true),
    ] {
        assert_eq!(disks.hold(Path::new(path)), own, "{path}");
    }
    assert!(!Disks::now().hold(Path::new("/proc/self/exe")));
}

/// Decided from the form alone: none of these computers is asked.
#[cfg(windows)]
#[test]
fn only_a_drive_of_this_computer_is_one() {
    use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOTE};
    let disks = Disks::now();
    for path in [
        r"\\server.invalid\share\x.exe",
        "//server.invalid/share/x.exe",
        r"\\?\UNC\server.invalid\share\x.exe",
        r"\\.\C:\Windows\System32\cmd.exe",
        r"\\?\GLOBALROOT\Device\Mup\server.invalid\share\x.exe",
        r"\Windows\System32\cmd.exe",
        r"C:Windows\System32\cmd.exe",
    ] {
        assert!(!disks.hold(Path::new(path)), "{path}");
    }
    assert!(disks.hold(Path::new(r"\\?\C:\Windows\System32\cmd.exe")));
    assert!(is_own(DRIVE_FIXED));
    for kind in [0, 1, DRIVE_REMOTE] {
        assert!(!is_own(kind), "{kind}");
    }
}
