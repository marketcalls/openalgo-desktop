use super::*;

#[test]
fn a_session_spends_its_own_budget_whatever_the_address() {
    let checks = SessionChecks::default();
    let t0 = Instant::now();
    for _ in 0..SESSION_CHECK_FAILURES {
        assert!(checks.claim("stolen", t0).is_some());
    }
    assert!(checks.spent("stolen", t0));
    assert_eq!(checks.claim("stolen", t0), None);
    // Another session (the owner's) has its own budget.
    assert!(!checks.spent("owner", t0));
    assert!(checks.claim("owner", t0).is_some());
}

#[test]
fn a_check_given_back_does_not_count() {
    let checks = SessionChecks::default();
    let t0 = Instant::now();
    for _ in 0..SESSION_CHECK_FAILURES * 3 {
        let c = checks
            .claim("owner", t0)
            .expect("a right answer is never refused");
        checks.give_back(&c);
    }
    assert!(!checks.spent("owner", t0));
}

#[test]
fn the_budget_comes_back_after_its_window() {
    let checks = SessionChecks::default();
    let t0 = Instant::now();
    for _ in 0..SESSION_CHECK_FAILURES {
        let _ = checks.claim("s", t0);
    }
    assert_eq!(checks.claim("s", t0 + SESSION_CHECK_WINDOW / 2), None);
    let later = t0 + SESSION_CHECK_WINDOW;
    assert!(!checks.spent("s", later));
    assert!(checks.claim("s", later).is_some());
}
