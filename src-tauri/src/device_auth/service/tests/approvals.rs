//! The trader's side: lookup, approve, deny (web test_device_auth_requests.py).

use super::*;
use crate::device_auth::service::approval::{
    approve_request, deny_request, lookup_request, Approve, Refusal,
};
use crate::device_auth::tests::{lan, USER};
use crate::device_auth::{codes, store};
use serde_json::json;

const LAN_DEVICE: &str = "192.168.1.23";
const LAN_BROWSER: &str = "192.168.1.40";

fn row(fx: &Fx, device_code: &str) -> store::requests::RequestRow {
    let digest = codes::digest(fx.ctx(), device_code).unwrap();
    store::requests::by_device_code(&fx.conn(), &digest)
        .unwrap()
        .unwrap()
}

fn audit(fx: &Fx, event: &str) -> Vec<serde_json::Value> {
    let c = fx.ctx().logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT fields FROM device_auth_audit WHERE event = ?1 ORDER BY id")
        .unwrap();
    st.query_map([event], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|f| serde_json::from_str(&f.unwrap()).unwrap())
        .collect()
}

fn approve_as(
    fx: &Fx,
    user_code: &str,
    scopes: serde_json::Value,
    peer: &Peer,
    typed: Option<&str>,
    fresh: bool,
) -> std::result::Result<(), Refusal> {
    approve_request(
        fx.ctx(),
        &Approve {
            user_code,
            scopes: &scopes,
            typed_code: typed,
            username: USER,
            peer,
            password_fresh: fresh,
        },
    )
    .unwrap()
}

/// Web test/test_device_auth_requests.py::test_lookup_on_the_same_network
#[tokio::test]
async fn lookup_on_the_same_network() {
    let fx = Fx::new();
    let s = fx.start(
        &lan(LAN_DEVICE),
        Some("read:market read:account write:orders"),
    );
    fx.advance(20);
    let page = lookup_request(fx.ctx(), &s.user_code, USER, &lan(LAN_BROWSER))
        .unwrap()
        .unwrap();
    assert_eq!(page.client_name, "OpenAlgo Mobile");
    assert_eq!(page.device_name, "Pixel 9");
    assert_eq!(page.request_ip.as_deref(), Some(LAN_DEVICE));
    assert_eq!(page.request_network.as_deref(), Some("local network"));
    assert_eq!((page.age_seconds, page.expires_in), (20, 580));
    assert!(page.same_network && page.show_code);
    assert_eq!(page.user_code.as_deref(), Some(s.user_code.as_str()));
    let ticks: Vec<_> = page
        .scopes
        .iter()
        .map(|p| (p.name, p.ticked, p.label))
        .collect();
    assert_eq!(
        ticks,
        [
            ("read:market", true, "Market data"),
            ("read:account", true, "Account"),
            ("write:orders", false, "Trading")
        ]
    );
    let viewed = audit(&fx, "request.viewed");
    assert_eq!(viewed[0]["viewer"], USER);
    assert_eq!(viewed[0]["same_network"], true);
    // The page answers with sorted keys, as the web's jsonify.
    let text = serde_json::to_string(&page).unwrap();
    assert!(
        text.starts_with("{\"age_seconds\":20,\"client_id\""),
        "{}",
        text
    );
}

/// Web test/test_device_auth_requests.py::test_lookup_on_a_different_network_hides_the_code
#[tokio::test]
async fn lookup_on_a_different_network_hides_the_code() {
    let fx = Fx::new();
    let s = fx.start(&tunnel(), None);
    let page = lookup_request(fx.ctx(), &s.user_code, USER, &lan(LAN_BROWSER))
        .unwrap()
        .unwrap();
    assert!(!page.same_network && !page.show_code);
    assert_eq!(page.user_code, None);
    let text = serde_json::to_value(&page).unwrap().to_string();
    assert!(!text.contains("user_code"));
    assert!(!text.contains(&s.user_code));
    assert!(!text.contains(&codes::normalize_user_code(&s.user_code).unwrap()));
    assert_eq!(page.request_network.as_deref(), Some("unknown"));
}

/// Web test/test_device_auth_requests.py::test_lookup_names_only_a_recognised_host
#[tokio::test]
async fn lookup_names_only_a_recognised_host() {
    let fx = Fx::new();
    let s = fx.start(&lan(LAN_DEVICE), None);
    let page = lookup_request(fx.ctx(), &s.user_code, USER, &local())
        .unwrap()
        .unwrap();
    // 192.168.1.20 is not one of this machine's addresses in the test.
    if !crate::device_auth::network::host_is_recognised(fx.ctx(), "192.168.1.20:5000") {
        assert_eq!(page.request_host, None);
        assert!(!page.host_recognised);
    }
}

/// Web test/test_device_auth_requests.py::test_lookup_accepts_spacing_and_case
/// and test_lookup_returns_none_for_unknown_expired_and_decided_codes
#[tokio::test]
async fn lookup_of_unknown_expired_and_decided_codes_is_gone() {
    let fx = Fx::new();
    let viewer = lan(LAN_BROWSER);
    let look = |code: &str| lookup_request(fx.ctx(), code, USER, &viewer).unwrap();
    assert_eq!(look("BCDF-GHJK").unwrap_err(), Refusal::Gone);
    assert_eq!(look("nonsense").unwrap_err(), Refusal::Gone);
    let loose = fx.start(&local(), None);
    assert!(look(&loose.user_code.to_lowercase().replace('-', " ")).is_ok());
    let denied = fx.start(&lan("10.0.0.1"), None);
    assert!(deny_request(fx.ctx(), &denied.user_code, &viewer).unwrap());
    assert_eq!(look(&denied.user_code).unwrap_err(), Refusal::Gone);
    let approved = fx.start(&lan("10.0.0.2"), Some("read:market"));
    fx.approve(&approved.user_code, &["read:market"]);
    assert_eq!(look(&approved.user_code).unwrap_err(), Refusal::Gone);
    let expiring = fx.start(&lan("10.0.0.3"), None);
    fx.advance(601);
    assert_eq!(look(&expiring.user_code).unwrap_err(), Refusal::Gone);
}

/// Web test/test_device_auth_requests.py::test_writes_off_hides_trading_on_the_page
#[tokio::test]
async fn writes_off_hides_trading_on_the_page() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market read:account write:orders"));
    crate::device_auth::settings::change(fx.ctx(), &json!({"write_enabled": false}), USER).unwrap();
    let page = lookup_request(fx.ctx(), &s.user_code, USER, &local())
        .unwrap()
        .unwrap();
    let names: Vec<_> = page.scopes.iter().map(|p| p.name).collect();
    assert_eq!(names, ["read:market", "read:account"]);
}

/// Design 6.7: lookup and approval are refused while off or not ready;
/// deny works whatever the switch says.
#[tokio::test]
async fn lookup_and_approval_are_refused_while_off() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    crate::device_auth::settings::change(fx.ctx(), &json!({"enabled": false}), USER).unwrap();
    assert_eq!(
        lookup_request(fx.ctx(), &s.user_code, USER, &local())
            .unwrap()
            .unwrap_err(),
        Refusal::TurnedOff
    );
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &local(),
            None,
            true
        ),
        Err(Refusal::TurnedOff)
    );
    assert!(deny_request(fx.ctx(), &s.user_code, &local()).unwrap());
}

/// Web test/test_device_auth_requests.py::test_approval_needs_a_fresh_password
#[tokio::test]
async fn approval_needs_a_fresh_password() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &local(),
            None,
            false
        ),
        Err(Refusal::NotFresh)
    );
    assert_eq!(row(&fx, &s.device_code).status, "pending");
}

/// Web test/test_device_auth_requests.py::test_different_network_needs_the_typed_code
/// and test_the_third_mismatch_denies_the_request
#[tokio::test]
async fn a_different_network_needs_the_typed_code_and_three_wrong_codes_deny() {
    let fx = Fx::new();
    let s = fx.start(&tunnel(), Some("read:market"));
    let browser = lan(LAN_BROWSER);
    let ask = |typed: Option<&str>| {
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &browser,
            typed,
            true,
        )
    };
    assert_eq!(ask(None), Err(Refusal::CodeRequired));
    assert_eq!(ask(Some("BCDF-GHJK")), Err(Refusal::CodeMismatch));
    assert_eq!(ask(Some("BCDF-GHJL")), Err(Refusal::CodeMismatch));
    assert_eq!(ask(Some("BCDF-GHJM")), Err(Refusal::Denied));
    let r = row(&fx, &s.device_code);
    assert_eq!((r.status.as_str(), r.code_mismatches), ("denied", 3));
    let attempts: Vec<_> = audit(&fx, "request.code_mismatch")
        .iter()
        .map(|e| e["attempt"].clone())
        .collect();
    assert_eq!(attempts, [1, 2, 3].map(serde_json::Value::from));
    assert_eq!(audit(&fx, "request.denied")[0]["reason"], "code_mismatch");
    assert_eq!(fx.poll(&s.device_code).unwrap_err().error, "access_denied");
}

/// The typed code, right, from a different network: approved, and the
/// audit says it was typed.
#[tokio::test]
async fn the_right_typed_code_approves() {
    let fx = Fx::new();
    let s = fx.start(&tunnel(), Some("read:market"));
    let loose = s.user_code.to_lowercase();
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &lan(LAN_BROWSER),
            Some(&loose),
            true
        ),
        Ok(())
    );
    let approved = audit(&fx, "request.approved");
    assert_eq!(approved[0]["code_typed"], true);
    assert_eq!(approved[0]["same_network"], false);
}

/// Web test/test_device_auth_requests.py::test_trading_is_granted_only_when_posted,
/// test_bad_scope_sets_are_refused, test_a_scope_the_device_did_not_ask_for_is_refused
/// and test_trading_with_writes_off_is_refused
#[tokio::test]
async fn the_ticked_scopes_are_checked() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market write:orders"));
    for bad in [
        json!([]),
        json!("read:market"),
        json!([1]),
        json!(null),
        json!(["read:account"]),
        json!(["admin"]),
    ] {
        assert_eq!(
            approve_as(&fx, &s.user_code, bad.clone(), &local(), None, true),
            Err(Refusal::InvalidScope),
            "{}",
            bad
        );
    }
    crate::device_auth::settings::change(fx.ctx(), &json!({"write_enabled": false}), USER).unwrap();
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["write:orders"]),
            &local(),
            None,
            true
        ),
        Err(Refusal::InvalidScope)
    );
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market", "read:market"]),
            &local(),
            None,
            true
        ),
        Ok(())
    );
    let r = row(&fx, &s.device_code);
    assert_eq!(
        r.granted_scopes.as_deref(),
        Some("read:market"),
        "Trading only when posted"
    );
}

/// Web test/test_device_auth_requests.py::test_no_api_key_is_refused
#[tokio::test]
async fn no_api_key_is_refused() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    crate::db::sqlite::api_keys::delete_all(&fx.conn()).unwrap();
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &local(),
            None,
            true
        ),
        Err(Refusal::NoApiKey)
    );
}

/// Web test/test_device_auth_requests.py::test_approving_an_unknown_or_decided_code_is_gone
/// and test_approval_records_the_approver
#[tokio::test]
async fn approval_records_the_approver_and_decides_once() {
    let fx = Fx::new();
    let s = fx.start(&lan(LAN_DEVICE), Some("read:market"));
    assert_eq!(
        approve_as(
            &fx,
            "BCDF-GHJK",
            json!(["read:market"]),
            &lan(LAN_BROWSER),
            None,
            true
        ),
        Err(Refusal::Gone)
    );
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &lan(LAN_BROWSER),
            None,
            true
        ),
        Ok(())
    );
    let r = row(&fx, &s.device_code);
    assert_eq!(r.status, "approved");
    assert_eq!(r.approved_by.as_deref(), Some(USER));
    assert_eq!(r.approver_ip.as_deref(), Some(LAN_BROWSER));
    assert_eq!(r.approver_network.as_deref(), Some("local network"));
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &lan(LAN_BROWSER),
            None,
            true
        ),
        Err(Refusal::Gone)
    );
    assert!(!deny_request(fx.ctx(), &s.user_code, &local()).unwrap());
}

/// Design revision M5: approvals from a locked source are refused before
/// anything else is read.
#[tokio::test]
async fn approvals_from_a_locked_source_are_refused() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    let source = crate::server::ratelimit::SignInSource::Local;
    for _ in 0..crate::device_auth::service::freshness::MAX_FAILURES {
        let c = fx
            .ctx()
            .device_auth
            .approvals
            .claim(source, std::time::Instant::now())
            .unwrap();
        fx.ctx()
            .device_auth
            .approvals
            .failed(&c, std::time::Instant::now());
    }
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &local(),
            None,
            true
        ),
        Err(Refusal::Locked)
    );
    assert_eq!(
        approve_as(
            &fx,
            &s.user_code,
            json!(["read:market"]),
            &lan(LAN_BROWSER),
            None,
            true
        ),
        Ok(()),
        "another source is not locked"
    );
}

/// Web test/test_device_auth_requests.py::test_deny
#[tokio::test]
async fn deny() {
    let fx = Fx::new();
    let s = fx.start(&local(), None);
    assert!(deny_request(fx.ctx(), &s.user_code, &local()).unwrap());
    let r = row(&fx, &s.device_code);
    assert_eq!(r.status, "denied");
    assert_eq!(audit(&fx, "request.denied")[0]["reason"], "trader");
    assert!(!deny_request(fx.ctx(), &s.user_code, &local()).unwrap());
    let e = fx.poll(&s.device_code).unwrap_err();
    assert_eq!(
        (e.error, e.description),
        (
            "access_denied",
            concat!("The sign-in was denied on ", crate::product_name!(), ".")
        )
    );
}
