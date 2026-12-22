//! `openalgo-server setup-link` against a real data folder.

use super::*;
use crate::headless::account::tests::{set_up_plain, PASSWORD};
use crate::services::setup_link::{check, Check, FILE};

/// The token printed in a link: what follows `/setup#`.
fn token_of(text: &str) -> String {
    let (_, rest) = text.split_once("/setup#").expect("no link printed");
    rest.split_whitespace().next().unwrap().to_string()
}

/// The link starts with the site's address and carries a token the server
/// accepts; only its hash is in the folder, owner-only; a new link
/// replaces the last one.
#[test]
fn a_link_for_a_folder_without_an_account() {
    let dir = tempfile::tempdir().unwrap();
    let text = issue(dir.path(), Some("https://algo.example.com")).unwrap();
    assert!(text.contains("https://algo.example.com/setup#"), "{}", text);
    let first = token_of(&text);
    assert!(first.len() >= 43, "{}", first);
    let now = chrono::Utc::now();
    assert_eq!(check(dir.path(), &first, now), Check::Valid);
    let stored = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!stored.contains(&first), "the token itself was stored");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let second = token_of(&issue(dir.path(), None).unwrap());
    assert_ne!(first, second);
    assert_eq!(check(dir.path(), &first, now), Check::Invalid);
    assert_eq!(check(dir.path(), &second, now), Check::Valid);
}

/// With an account there is nothing to set up: no link, and an old one is
/// deleted; the refusal is its own kind (exit code 3), not a text. A
/// missing folder is refused otherwise.
#[test]
fn no_link_once_the_account_exists() {
    let dir = tempfile::tempdir().unwrap();
    let old = token_of(&issue(dir.path(), None).unwrap());
    set_up_plain(dir.path());
    let e = issue(dir.path(), None).unwrap_err();
    assert!(matches!(e, Refusal::AccountExists), "{:?}", e);
    assert_eq!(check(dir.path(), &old, chrono::Utc::now()), Check::Invalid);
    assert!(!dir.path().join(FILE).exists());
    match issue(&dir.path().join("missing"), None).unwrap_err() {
        Refusal::Other(e) => assert!(e.starts_with("There is no data folder"), "{}", e),
        other => panic!("{:?}", other),
    }
    let _ = PASSWORD;
}
