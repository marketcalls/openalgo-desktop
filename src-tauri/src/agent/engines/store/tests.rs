use super::*;
use crate::agent::engines::pins;

fn now() -> DateTime<Utc> {
    "2027-01-02T04:00:00Z".parse().unwrap()
}

fn open() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    pins::migrate(&conn).unwrap();
    conn
}

#[test]
fn only_an_engine_that_passed_is_switched_on() {
    let conn = open();
    assert_eq!(read(&conn, "claude_code").unwrap(), Kept::default());
    assert!(!switch(&conn, "claude_code", true, now()).unwrap());
    confined(&conn, "claude_code", "f1", true, now()).unwrap();
    let kept = read(&conn, "claude_code").unwrap();
    assert!(kept.enabled && kept.confinement == Confinement::Confined);
    assert_eq!(kept.fingerprint.as_deref(), Some("f1"));
    assert!(switch(&conn, "claude_code", false, now()).unwrap());
    assert!(switch(&conn, "claude_code", true, now()).unwrap());

    not_confined(&conn, "claude_code", "It used Bash.", now()).unwrap();
    let kept = read(&conn, "claude_code").unwrap();
    assert_eq!(kept.confinement, Confinement::CannotConfine);
    assert_eq!((kept.enabled, kept.fingerprint), (false, None));
    assert_eq!(kept.reason.as_deref(), Some("It used Bash."));
    assert!(!switch(&conn, "claude_code", true, now()).unwrap());
    // Another engine's are its own.
    assert_eq!(read(&conn, "codex").unwrap(), Kept::default());
}

#[test]
fn a_path_and_a_test_are_kept_beside_it() {
    let conn = open();
    give_path(&conn, "claude_code", Some("/opt/claude"), now()).unwrap();
    let test = Tested {
        at: now().timestamp(),
        result: "inconclusive".into(),
        message: "It took too long.".into(),
        version: Some("2.1.300".into()),
    };
    tested(&conn, "claude_code", &test, now()).unwrap();
    let kept = read(&conn, "claude_code").unwrap();
    assert_eq!(kept.by_hand.as_deref(), Some("/opt/claude"));
    assert_eq!(kept.tested, Some(test));
    give_path(&conn, "claude_code", None, now()).unwrap();
    assert_eq!(read(&conn, "claude_code").unwrap().by_hand, None);
}
