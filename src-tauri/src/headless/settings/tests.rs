use super::*;

fn set(key: PublicAddress, value: &str) -> ConfigChange {
    ConfigChange::Set {
        key,
        value: value.into(),
    }
}

#[test]
fn sets_and_shows_the_public_addresses_of_a_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("main");
    let shown = apply(&data, ConfigChange::Show).unwrap();
    assert!(shown.contains("host_server   (not set)"), "{}", shown);
    apply(
        &data,
        set(PublicAddress::HostServer, "https://algo.example.com"),
    )
    .unwrap();
    let shown = apply(
        &data,
        set(PublicAddress::WebsocketUrl, "wss://algo.example.com/ws"),
    )
    .unwrap();
    assert_eq!(
        shown,
        "host_server   https://algo.example.com\nwebsocket_url wss://algo.example.com/ws"
    );
    // Kept: a later open reads them back.
    assert_eq!(apply(&data, ConfigChange::Show).unwrap(), shown);
    // An empty value clears one.
    let shown = apply(&data, set(PublicAddress::HostServer, "")).unwrap();
    assert!(shown.starts_with("host_server   (not set)\n"), "{}", shown);
}

#[test]
fn refuses_while_a_server_has_the_folder_open() {
    let dir = tempfile::tempdir().unwrap();
    let held = DataFolderLock::acquire(dir.path()).unwrap();
    let e = apply(
        dir.path(),
        set(PublicAddress::HostServer, "https://algo.example.com"),
    )
    .unwrap_err();
    assert!(e.starts_with("An OpenAlgo server is running"), "{}", e);
    assert!(apply(dir.path(), ConfigChange::Show).is_err());
    drop(held);
    assert!(apply(dir.path(), ConfigChange::Show).is_ok());
}

/// L3 (pre-release review 2026-12-22): a folder another user owns is
/// refused before a lock file is written in it, as `setup` and `reset`
/// refuse it. Run as root, `config` left root's files in the service's
/// folder.
#[cfg(unix)]
#[test]
fn refuses_a_folder_of_another_user() {
    use std::os::unix::fs::MetadataExt;
    let system = Path::new("/usr");
    // SAFETY: geteuid takes nothing and cannot fail.
    if std::fs::metadata(system).unwrap().uid() == unsafe { libc::geteuid() } {
        return; // The tests run as root: no such folder.
    }
    let e = apply(system, ConfigChange::Show).unwrap_err();
    assert!(e.contains("belongs to another user"), "{}", e);
    assert!(e.contains("openalgo-server config --data /usr"), "{}", e);
}

/// L3's other half: with a lock file it cannot open, a command cannot tell
/// whether a server has the folder open, and opens nothing.
#[cfg(unix)]
#[test]
fn refuses_a_folder_whose_lock_it_cannot_open() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("main");
    // Not a file: nobody can open it to write, root neither.
    std::fs::create_dir_all(data.join(crate::db::upgrade::LOCK_FILE)).unwrap();
    let e = apply(&data, ConfigChange::Show).unwrap_err();
    assert!(e.contains("keeps two servers from using"), "{}", e);
    assert!(!crate::db::upgrade::holds_stores(&data), "nothing opened");
    assert!(DataFolderLock::acquire(&data).unwrap().is_none());
}

#[test]
fn refuses_an_address_before_opening_anything() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("never");
    for (key, bad) in [
        (PublicAddress::HostServer, "algo.example.com"),
        (PublicAddress::HostServer, "https://algo.example.com/path"),
        (PublicAddress::WebsocketUrl, "https://algo.example.com/ws"),
        (
            PublicAddress::WebsocketUrl,
            "wss://user@algo.example.com/ws",
        ),
    ] {
        assert!(apply(&data, set(key, bad)).is_err(), "{}", bad);
    }
    assert!(!data.exists(), "a refused value opened the folder");
}

/// A folder that does not open is answered as the desktop's window answers
/// it: the file, that nothing was deleted, and what to do.
#[test]
fn a_damaged_database_is_named_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    apply(dir.path(), ConfigChange::Show).unwrap();
    let main = dir.path().join("openalgo.db");
    let damaged = b"not the account database any more".repeat(400);
    std::fs::write(&main, &damaged).unwrap();
    let e = apply(dir.path(), ConfigChange::Show).unwrap_err();
    assert!(e.contains("openalgo.db is damaged"), "{}", e);
    assert!(e.contains("Nothing was deleted"), "{}", e);
    assert_eq!(std::fs::read(&main).unwrap(), damaged);
}
