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
