//! The address of an automation as a stranger and as its caller meet it: the
//! cases of the web's `test/test_agent_routine_triggers.py`
//! (`TestWebhookCalls`), and what the desktop holds beyond it: one answer for
//! every address that opens nothing.

use super::security::from_peer;
use super::*;
use crate::agent::routines::store::runs::Run;
use crate::agent::routines::store::{self, runs};
use crate::agent::routines::switches;
use crate::agent::routines::webhooks::address::{digest, new_token};
use crate::agent::routines::webhooks::{self, Answered, Call};
use chrono::Duration;

const LAN: &str = "192.168.1.70";

struct Desk {
    h: H,
    cookie: String,
    csrf: String,
    id: i64,
    /// The path of its address.
    path: String,
}

async fn desk_with(more: Value) -> Desk {
    let h = H::new();
    h.setup();
    // No run has its turn here: what is tested is how it is taken in.
    h.ctx().agent.unattended().set_sources(&[]);
    let (cookie, csrf) = h.session(true);
    let mut d = Desk {
        h,
        cookie,
        csrf,
        id: 0,
        path: String::new(),
    };
    let mut body = json!({"name": "Alert desk", "task": "Read it.", "trigger": "webhook"});
    for (field, value) in more.as_object().unwrap() {
        body[field] = value.clone();
    }
    let (s, v) = d
        .trader("POST", "/agent/api/bots/builtin/routines", body)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    d.id = v["data"]["id"].as_i64().unwrap();
    let address = &v["data"]["address"];
    d.path = address.as_str().map(path_of).unwrap_or_default();
    d
}

async fn desk() -> Desk {
    desk_with(json!({})).await
}

fn path_of(address: &str) -> String {
    address[address.find("/agent/").unwrap()..].to_string()
}

impl Desk {
    /// The trader's own browser.
    async fn trader(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let mut r = post_json(path, body);
        *r.method_mut() = method.parse().unwrap();
        self.h
            .json(with_session(r, &self.cookie, Some(&self.csrf)))
            .await
    }

    /// A service on the network, with no session.
    async fn calls(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.h.json(from_peer(post_json(path, body), LAN)).await
    }

    fn conn(&self) -> crate::db::sqlite::DbConn {
        self.h.ctx().sqlite.conn().unwrap()
    }

    fn runs(&self) -> Vec<Run> {
        runs::newest(&self.conn(), self.id, 500).unwrap()
    }

    /// The run that waits answers, and ends.
    fn runs_through(&self) {
        let conn = self.conn();
        conn.execute(
            "UPDATE ag_routine_run
             SET status = 'started', started_at = scheduled_for, finished_at = scheduled_for
             WHERE status = 'waiting'",
            [],
        )
        .unwrap();
    }

    async fn address(&self) -> (StatusCode, Value) {
        let path = format!("/agent/api/routines/{}/address", self.id);
        self.trader("POST", &path, json!({})).await
    }
}

#[tokio::test]
async fn the_address_is_shown_once_and_only_its_digest_is_kept() {
    let d = desk().await;
    let token = d.path.strip_prefix(webhooks::PATH).unwrap();
    let (_, listed) = d
        .trader("GET", "/agent/api/bots/builtin/routines", json!({}))
        .await;
    let card = &listed["data"][0];
    assert_eq!(card["described"], "When its webhook is called");
    assert_eq!(
        (&card["has_address"], &card["next_at"], &card["address"]),
        (&json!(true), &Value::Null, &Value::Null)
    );
    assert!(!listed.to_string().contains(token));
    let kept: String = d
        .conn()
        .query_row("SELECT webhook_hash FROM ag_routine", [], |r| r.get(0))
        .unwrap();
    // Not by the code under test: it would agree with itself.
    let sha256 = <sha2::Sha256 as sha2::Digest>::digest(token.as_bytes());
    assert_eq!(kept, hex::encode(sha256));
}

/// An address names the host it is called at, never the one a request named.
#[tokio::test]
async fn the_address_is_at_the_configured_host() {
    let d = desk().await;
    let sql = "UPDATE settings SET host_server = 'https://algo.example.com/'";
    d.conn().execute(sql, []).unwrap();
    d.h.ctx().reload_config().unwrap();
    let address = webhooks::address::full(d.h.ctx(), "oaar_x");
    assert_eq!(address, "https://algo.example.com/agent/webhook/oaar_x");
}

#[tokio::test]
async fn a_call_is_kept_as_a_run_that_waits() {
    let d = desk().await;
    let (s, v) = d.calls(&d.path, json!({"signal": "breakout"})).await;
    let run = d.runs().remove(0);
    assert_eq!(
        (s, v),
        (
            StatusCode::ACCEPTED,
            json!({"status": "accepted", "run": run.id})
        )
    );
    assert_eq!(
        (run.status.as_str(), run.source.as_str()),
        ("waiting", "webhook")
    );
}

type Change = fn(&Desk);

/// What makes an address open nothing.
const CLOSED: [(&str, Change); 8] = [
    ("paused", |d| {
        let sql = "UPDATE ag_routine SET enabled = 0";
        d.conn().execute(sql, []).unwrap();
    }),
    ("its bot runs none", |d| {
        let sql = "UPDATE ag_builtin_bot SET automations_on = 0";
        d.conn().execute(sql, []).unwrap();
    }),
    ("Pause all", |d| {
        switches::set_all_paused(&d.conn(), true, d.h.ctx().now()).unwrap();
    }),
    ("replaced", |d| {
        store::address::set(&d.conn(), d.id, &digest(&new_token())).unwrap();
    }),
    ("deleted", |d| {
        store::delete(&d.conn(), d.id, USER).unwrap();
    }),
    ("another trader's", |d| {
        let sql = "UPDATE ag_routine SET user_id = 'somebody'";
        d.conn().execute(sql, []).unwrap();
    }),
    ("signed out", |d| d.h.ctx().sessions.clear()),
    ("locked", |d| d.h.ctx().security.lock()),
];

/// An answer that differs would say which addresses there are, and which of
/// them will open again.
#[tokio::test]
async fn every_address_that_opens_nothing_gets_the_same_answer() {
    let unknown = (
        StatusCode::NOT_FOUND,
        json!({"status": "error", "message": webhooks::UNKNOWN}),
    );
    for other in [new_token(), "not-a-token".into(), "%FF".into()] {
        let d = desk().await;
        let path = format!("{}{}", webhooks::PATH, other);
        assert_eq!(d.calls(&path, json!({"a": 1})).await, unknown, "{}", other);
    }
    for (what, close) in CLOSED {
        let d = desk().await;
        close(&d);
        assert_eq!(d.calls(&d.path, json!({"a": 1})).await, unknown, "{}", what);
        assert!(d.runs().is_empty(), "{}", what);
    }
}

/// TradingView goes on calling a paused automation, from the address all its
/// alerts come from.
#[tokio::test]
async fn a_call_to_a_closed_address_bans_nobody() {
    let d = desk().await;
    CLOSED[0].1(&d);
    d.calls(&d.path, json!({"a": 1})).await;
    d.calls("/agent/webhook/a/b", json!({})).await;
    d.h.ctx().monitor.drain_now(d.h.ctx());
    let logs = d.h.ctx().logs.conn().unwrap();
    let sql = "SELECT paths_attempted FROM error_404_tracker";
    let counted: String = logs.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(counted, "[\"/agent/webhook/<redacted>/b\"]");
}

/// The eleventh call in a minute is refused with the same words, to one that
/// will open again as to one that never did.
#[tokio::test]
async fn a_closed_address_counts_as_a_wrong_one() {
    let mut last = Vec::new();
    for known in [true, false] {
        let d = desk().await;
        CLOSED[0].1(&d);
        let path = match known {
            true => d.path.clone(),
            false => format!("{}{}", webhooks::PATH, new_token()),
        };
        for n in 0..10 {
            let (s, _) = d.calls(&path, json!({"n": n})).await;
            assert_eq!(s, StatusCode::NOT_FOUND);
        }
        last.push(d.calls(&path, json!({"n": 11})).await);
    }
    assert_eq!(last[0].0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(last[0], last[1]);
}

/// The route looked at it, and it closed before the call was taken in.
#[tokio::test]
async fn an_address_is_looked_at_again_when_the_call_is_taken_in() {
    for (what, close) in CLOSED {
        let d = desk().await;
        let token = d.path.strip_prefix(webhooks::PATH).unwrap();
        assert_eq!(webhooks::find(d.h.ctx(), token).await.unwrap(), Some(d.id));
        close(&d);
        let came = webhooks::receive(d.h.ctx(), token, Call::default()).await;
        assert_eq!(came.unwrap(), Answered::Unknown, "{}", what);
        assert!(d.runs().is_empty(), "{}", what);
    }
}

#[tokio::test]
async fn a_call_sent_again_runs_once() {
    let d = desk().await;
    let (s, first) = d.calls(&d.path, json!({"symbol": "NIFTY"})).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let again = json!({"status": "duplicate", "run": first["run"]});
    for seconds in [0, 30, 29] {
        d.h.t.clock.advance(Duration::seconds(seconds));
        let came = d.calls(&d.path, json!({"symbol": "NIFTY"})).await;
        assert_eq!(came, (StatusCode::OK, again.clone()));
        d.runs_through();
    }
    // A minute after the first the same words are news.
    d.h.t.clock.advance(Duration::seconds(2));
    let (s, _) = d.calls(&d.path, json!({"symbol": "NIFTY"})).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    d.runs_through();

    let named = |body: Value| {
        let mut r = from_peer(post_json(&d.path, body), LAN);
        r.headers_mut()
            .insert("idempotency-key", "abc".parse().unwrap());
        d.h.json(r)
    };
    let (s, first) = named(json!({"x": 1})).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    d.runs_through();
    d.h.t.clock.advance(Duration::hours(2));
    let (s, second) = named(json!({"x": 2})).await;
    assert_eq!((s, &second["run"]), (StatusCode::OK, &first["run"]));
    assert_eq!(d.runs().len(), 3);
}

#[tokio::test]
async fn a_call_behind_a_run_that_waits_is_skipped_and_says_so() {
    let d = desk().await;
    d.calls(&d.path, json!({"n": 1})).await;
    let (s, v) = d.calls(&d.path, json!({"n": 2})).await;
    assert_eq!((s, &v["status"]), (StatusCode::CONFLICT, &json!("skipped")));
    assert!(
        v["message"].as_str().unwrap().starts_with("Skipped"),
        "{}",
        v
    );
}

#[tokio::test]
async fn a_call_past_the_daily_limit_is_refused_as_one_too_many() {
    let d = desk_with(json!({"ai_runs_per_day": 1})).await;
    d.calls(&d.path, json!({"n": 1})).await;
    d.runs_through();
    let (s, v) = d.calls(&d.path, json!({"n": 2})).await;
    assert_eq!(
        (s, &v["status"]),
        (StatusCode::TOO_MANY_REQUESTS, &json!("skipped"))
    );
}

/// Each call can start an answer that costs money, so the address is counted
/// whoever calls; and what strangers try never closes it.
#[tokio::test]
async fn an_address_takes_ten_calls_a_minute_whoever_calls() {
    let d = desk().await;
    for _ in 0..12 {
        let wrong = format!("{}{}", webhooks::PATH, new_token());
        d.calls(&wrong, json!({})).await;
    }
    for n in 0..10 {
        let (s, v) = d.calls(&d.path, json!({"n": n})).await;
        assert!(
            s == StatusCode::ACCEPTED || s == StatusCode::CONFLICT,
            "{}: {} {}",
            n,
            s,
            v
        );
    }
    let other = from_peer(post_json(&d.path, json!({"n": 11})), "192.168.1.71");
    let (s, headers, _) = d.h.send(other).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers[header::RETRY_AFTER], "60");
}

/// Refused by its declared length before a byte is read, and by its own
/// length when it declares none.
#[tokio::test]
async fn a_body_that_is_too_large_is_refused() {
    let d = desk().await;
    let large = "x".repeat(webhooks::payload::MAX_BODY_BYTES + 1);
    let unread = futures_util::stream::poll_fn(
        |_| -> std::task::Poll<Option<Result<String, std::io::Error>>> {
            panic!("its body was read")
        },
    );
    let declared = Request::post(&d.path)
        .header(header::CONTENT_LENGTH, large.len())
        .body(Body::from_stream(unread))
        .unwrap();
    let (s, _, _) = d.h.send(from_peer(declared, LAN)).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    let parts = [large.clone()].map(Ok::<_, std::io::Error>);
    let undeclared = Request::post(&d.path)
        .body(Body::from_stream(futures_util::stream::iter(parts)))
        .unwrap();
    let (s, _, _) = d.h.send(from_peer(undeclared, LAN)).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    let not_text = Request::post(&d.path).body(Body::from(&b"\xff\xfe"[..]));
    let (s, v) = d.h.json(from_peer(not_text.unwrap(), LAN)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert!(d.runs().is_empty());
}

/// Whoever had the old address may have started what still waits.
#[tokio::test]
async fn replacing_the_address_ends_the_old_one_and_what_it_started() {
    let d = desk().await;
    d.calls(&d.path, json!({"n": 1})).await;
    let (s, v) = d.address().await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let fresh = path_of(v["data"]["address"].as_str().unwrap());
    let run = d.runs().remove(0);
    assert_eq!(run.status, "skipped");
    assert!(run.outcome.unwrap().contains("address was replaced"));
    let (s, _) = d.calls(&d.path, json!({"n": 2})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = d.calls(&fresh, json!({"n": 3})).await;
    assert_eq!(s, StatusCode::ACCEPTED);
}

/// An account reset is for when somebody else got in: every address ends,
/// and what one of them started.
#[tokio::test]
async fn an_account_reset_ends_every_address_and_what_it_started() {
    let d = desk().await;
    d.calls(&d.path, json!({"n": 1})).await;
    crate::services::auth_service::AuthService::reset_account_everywhere(d.h.ctx())
        .await
        .unwrap();
    let run = d.runs().remove(0);
    assert_eq!(run.status, "skipped");
    let left: i64 = d
        .conn()
        .query_row("SELECT COUNT(webhook_hash) FROM ag_routine", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
    let (s, _) = d.calls(&d.path, json!({"n": 2})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_one_a_webhook_starts_has_an_address() {
    let d = desk_with(json!({"trigger": "event", "event": {"on": "order_filled"}})).await;
    assert_eq!(d.path, "", "its card shows an address");
    let (s, v) = d.address().await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        v["message"].as_str().unwrap().contains("by its webhook"),
        "{}",
        v
    );
}

/// Security review S-06: the route is kept in the logs, its secret never,
/// for an address that opens, one that does not, and a mistyped one.
#[tokio::test]
async fn the_address_is_in_no_log() {
    let d = desk().await;
    let token = d.path.strip_prefix(webhooks::PATH).unwrap();
    for path in [
        d.path.clone(),
        format!("/AGENT/WEBHOOK/{}", token),
        format!("{}/more", d.path),
    ] {
        d.calls(&path, json!({"n": path})).await;
    }
    d.address().await;
    let (s, v) = d.calls(&d.path, json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(!v.to_string().contains(token));
    d.h.ctx().monitor.drain_now(d.h.ctx());
    let logs = d.h.ctx().logs.conn().unwrap();
    let read = |sql: &str| -> Vec<String> {
        let mut rows = logs.prepare(sql).unwrap();
        let rows = rows.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    };
    let paths = read("SELECT path FROM traffic_logs");
    let kept = |path: &str| paths.iter().any(|p| p == path);
    assert!(kept("/agent/webhook/<redacted>"), "{:?}", paths);
    assert!(kept("/AGENT/WEBHOOK/<redacted>"), "{:?}", paths);
    let tried = read("SELECT paths_attempted FROM error_404_tracker");
    for text in paths.iter().chain(&tried) {
        assert!(!text.contains(token), "{}", text);
    }
}
