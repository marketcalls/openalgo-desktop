//! Which 404s count toward the auto-ban of an address (pre-release review
//! 2026-12-22, L2): a scanner's. Not those another site's page makes the
//! trader's browser send, nor a signed-in session's own: with the ban on,
//! either could shut the trader's own address out.

use super::*;

/// A device on the network.
const VISITOR: &str = "192.168.1.77";

/// The 404 auto-ban on, after five.
fn ban_after_five(h: &H) {
    let c = h.ctx().sqlite.conn().unwrap();
    let mut st = crate::db::sqlite::webui::security_settings(&c).unwrap();
    st.auto_ban_enabled = true;
    st.threshold_404 = 5;
    crate::db::sqlite::webui::set_security_settings(&c, &st).unwrap();
    drop(c);
    h.ctx().monitor.invalidate_settings();
}

/// Whether ten 404s of `request` from the visitor get its address banned.
async fn banned_by(request: impl Fn(&H, u32) -> Request<Body>) -> bool {
    let h = H::new();
    h.setup();
    ban_after_five(&h);
    for n in 0..10 {
        let r = super::security::from_peer(request(&h, n), VISITOR);
        let (s, _, _) = h.send(r).await;
        if s == StatusCode::NOT_FOUND {
            continue;
        }
        assert_eq!(s, StatusCode::FORBIDDEN, "banned already");
    }
    h.ctx().monitor.drain_now(h.ctx());
    h.ctx().monitor.is_banned(VISITOR, h.ctx().now())
}

fn missing(n: u32) -> Request<Body> {
    get(&format!("/no-such-page-{}.php", n))
}

fn fetched(mut r: Request<Body>, site: &str, mode: &str, dest: &str) -> Request<Body> {
    for (name, value) in [
        ("sec-fetch-site", site),
        ("sec-fetch-mode", mode),
        ("sec-fetch-dest", dest),
    ] {
        r.headers_mut().insert(name, value.parse().unwrap());
    }
    r
}

#[tokio::test]
async fn a_scanners_404s_are_counted() {
    assert!(banned_by(|_, n| missing(n)).await);
    assert!(
        banned_by(|_, n| fetched(missing(n), "none", "navigate", "document")).await,
        "addresses typed into a browser"
    );
}

#[tokio::test]
async fn another_sites_page_never_gets_the_visitor_banned() {
    assert!(!banned_by(|_, n| fetched(missing(n), "cross-site", "no-cors", "image")).await);
}

#[tokio::test]
async fn a_signed_in_session_is_no_scanner() {
    let signed_in = |user: bool| {
        move |h: &H, n: u32| {
            let (cookie, _) = h.session(user);
            with_session(missing(n), &cookie, None)
        }
    };
    assert!(!banned_by(signed_in(true)).await);
    assert!(banned_by(signed_in(false)).await, "a session alone is not");
}
