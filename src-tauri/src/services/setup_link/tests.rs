//! The setup link's token: issued, checked, expired, replaced, forgotten.

use super::*;

fn now() -> DateTime<Utc> {
    Utc::now()
}

/// A token works until a new one replaces it or the link is forgotten; a
/// missing, short, foreign or altered token never does.
#[test]
fn only_the_current_token_is_valid() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(check(dir.path(), "", now()), Check::Invalid);
    let token = issue(dir.path(), now()).unwrap();
    let t = token.expose().to_string();
    assert_eq!(t.len(), 43);
    assert_eq!(check(dir.path(), &t, now()), Check::Valid);
    assert_eq!(check(dir.path(), "", now()), Check::Invalid);
    assert_eq!(check(dir.path(), &t[..42], now()), Check::Invalid);
    let mut altered = t.clone().into_bytes();
    altered[0] = if altered[0] == b'A' { b'B' } else { b'A' };
    let altered = String::from_utf8(altered).unwrap();
    assert_eq!(check(dir.path(), &altered, now()), Check::Invalid);
    assert_eq!(check(dir.path(), &format!("{} ", t), now()), Check::Invalid);

    let next = issue(dir.path(), now()).unwrap();
    assert_eq!(check(dir.path(), &t, now()), Check::Invalid);
    assert_eq!(check(dir.path(), next.expose(), now()), Check::Valid);
    forget(dir.path());
    assert_eq!(check(dir.path(), next.expose(), now()), Check::Invalid);
    forget(dir.path());
}

/// Seven days to the second, then expired; the token itself is never
/// written, only its hash.
#[test]
fn a_link_expires_after_seven_days() {
    let dir = tempfile::tempdir().unwrap();
    let issued = now();
    let token = issue(dir.path(), issued).unwrap();
    let t = token.expose();
    let edge = issued + Duration::days(VALID_FOR_DAYS);
    assert_eq!(check(dir.path(), t, edge), Check::Valid);
    assert_eq!(
        check(dir.path(), t, edge + Duration::seconds(1)),
        Check::Expired
    );
    let record = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!record.contains(t));
    assert!(record.starts_with("v1 "), "{}", record);
}

/// A damaged record refuses every token rather than failing open.
#[test]
fn a_damaged_record_refuses_every_token() {
    let dir = tempfile::tempdir().unwrap();
    let token = issue(dir.path(), now()).unwrap();
    std::fs::write(dir.path().join(FILE), "v1 nothex 12\n").unwrap();
    assert_eq!(check(dir.path(), token.expose(), now()), Check::Invalid);
    std::fs::write(dir.path().join(FILE), "").unwrap();
    assert_eq!(check(dir.path(), token.expose(), now()), Check::Invalid);
}

/// No database, or one without tables yet, holds no account.
#[test]
fn a_new_folder_has_no_account() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!account_exists(dir.path()).unwrap());
    rusqlite::Connection::open(dir.path().join("openalgo.db")).unwrap();
    assert!(!account_exists(dir.path()).unwrap());
}

/// The instance asks for its link while the record is there, also an
/// expired or damaged one, and when its presence cannot be told.
#[test]
fn the_record_is_the_mode() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!required(dir.path()));
    issue(dir.path(), now() - Duration::days(VALID_FOR_DAYS + 1)).unwrap();
    assert!(required(dir.path()));
    std::fs::write(dir.path().join(FILE), "damaged").unwrap();
    assert!(required(dir.path()));
    forget(dir.path());
    assert!(!required(dir.path()));
    // On Unix a path through a file is an error other than "not found"
    // (Windows reports it as not found).
    #[cfg(unix)]
    {
        let not_a_folder = dir.path().join("file");
        std::fs::write(&not_a_folder, "").unwrap();
        assert!(required(&not_a_folder));
    }
}
