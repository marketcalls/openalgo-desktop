use super::*;

#[test]
fn reads_the_status_line_only() {
    assert_eq!(
        status_code(b"HTTP/1.1 503 Service Unavailable\r\ncontent-type: x"),
        Some(503)
    );
    assert_eq!(status_code(b"HTTP/1.0 400 Bad Request\r\n"), Some(400));
    assert_eq!(status_code(b"SSH-2.0-OpenSSH\r\n"), None);
    assert_eq!(status_code(b""), None);
}

#[test]
fn a_server_on_every_interface_is_asked_on_loopback() {
    let any: SocketAddr = "0.0.0.0:5001".parse().unwrap();
    assert_eq!(probe_address(any), "127.0.0.1:5001".parse().unwrap());
    let lan: SocketAddr = "192.168.1.5:5000".parse().unwrap();
    assert_eq!(probe_address(lan), lan);
}

#[test]
fn nobody_answering_is_said_plainly() {
    // A port nothing listens on: bound, then released.
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert!(answer(free).starts_with("not answering on 127.0.0.1:"));
}

#[test]
fn the_healthcheck_fails_when_nobody_answers() {
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert_eq!(health(free), ExitCode::FAILURE);
}

/// L3 (pre-release review 2026-12-22): asking for the lock writes its file,
/// so the status of a folder another user owns is not asked for.
#[cfg(unix)]
#[test]
fn refuses_a_folder_of_another_user() {
    use std::os::unix::fs::MetadataExt;
    let system = Path::new("/usr");
    // SAFETY: geteuid takes nothing and cannot fail.
    if std::fs::metadata(system).unwrap().uid() == unsafe { libc::geteuid() } {
        return; // The tests run as root: no such folder.
    }
    assert_eq!(
        run(system, "127.0.0.1:9".parse().unwrap()),
        ExitCode::FAILURE
    );
}
