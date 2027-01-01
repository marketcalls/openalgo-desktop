//! An answer ends with the browser session that asked for it, whatever ends
//! that session: no question or approval of an ended session is answered,
//! and no order it approved is sent.
//!
//! The web lets an answer run on after a sign-out. The desktop does not: an
//! answer can hold an approved order, and the session that approved it is
//! signed out.

use super::live::{idle, meanwhile, messages_stored, order};
use super::*;
use crate::agent::contract::model::ProviderCredentials;
use crate::agent::conversations::store;
use crate::agent::plan::{NoPlanSignIn, PlanSignIn};
use crate::agent::run::registry::{Ask, LiveTurns};
use crate::server::session_checks;
use crate::session::web::WebSessionStore;
use parking_lot::Mutex;
use std::sync::{Barrier, Weak};

const NEW: &str = "Fresh@12345";

pub(super) type End = fn(&AppState, &str);

/// Every way a signed-in session ends, as the app does each.
pub(super) const ENDS: [(&str, End); 9] = [
    ("a password change", |app, _| {
        AuthService::change_password(app, USER, "Str0ng!Passw0rd", NEW, NEW).unwrap();
    }),
    ("too many wrong passwords in the session", |app, id| {
        while session_checks::claim(app, id).is_some() {}
    }),
    ("a sign-out of this session only", |app, id| {
        app.sessions.remove(id);
    }),
    ("a new sign-in in the same browser", |app, id| {
        app.sessions.rotate(id, app.now());
    }),
    ("a sixth browser signing in", |app, _| {
        for _ in 0..crate::session::web::MAX_SIGNED_IN {
            let s = app.sessions.create(app.now());
            app.sessions.update(&s.id, |x| {
                x.user = Some(USER.into());
                x.authenticated_at = x.created_at;
            });
            app.sessions.cap_signed_in(&s.id);
        }
    }),
    ("a sign-out", |app, _| app.sessions.clear()),
    ("a fresh start", |app, _| {
        AuthService::start_fresh(app, NEW, NEW).unwrap();
    }),
    ("an account reset", |app, _| {
        AuthService::reset_account(app).unwrap();
    }),
    ("the daily boundary", |app, _| {
        let soon = app.now() + chrono::Duration::seconds(1);
        app.sessions.end_before(soon);
    }),
];

/// The runs whose order was sent.
static SENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// An order tool that takes a moment to check an order before it sends it.
struct Order(ToolSpec);

#[async_trait]
impl AgentTool for Order {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        SENT.lock().push(ctx.run_id.clone());
        ToolOutcome::json(&json!({"placed": args}))
    }
}

fn order_tools(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    vec![Arc::new(Order(ToolSpec {
        name: "place_order",
        description: "Place an order.".into(),
        parameters: json!({
            "type": "object",
            "properties": {"symbol": {"type": "string"}, "quantity": {"type": "integer"}},
            "required": ["symbol"],
            "additionalProperties": false
        }),
        needs_approval: true,
    }))]
}

const ORDERS: &[ToolGroup] = &[ToolGroup {
    key: "test",
    surfaces: Surfaces::ALL,
    requires: &[],
    order: 10,
    description: "",
    build: order_tools,
}];

fn sent(run_id: &Value) -> bool {
    SENT.lock().iter().any(|r| r == run_id)
}

/// A trader looking at an order card, and the request that approves it.
async fn with_a_card() -> (Harness, i64, Value) {
    let h = harness(vec![order(), Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(ORDERS);
    let (confirm, conv) = paused(&h).await;
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    (h, conv, approve)
}

fn cards(h: &Harness, conv: i64) -> usize {
    let conn = h.ctx().sqlite.conn().unwrap();
    store::open_approvals(&conn, conv, h.ctx().now())
        .unwrap()
        .len()
}

#[tokio::test]
async fn an_answer_ends_with_its_session_whatever_ends_it() {
    for (how, end) in ENDS {
        let h = harness(vec![Reply::Hang]).await;
        let (_, body) = open_until_start(&h, json!({"message": "think"})).await;
        end(h.ctx(), h.browser_session());
        assert_eq!(rest(body).await.last().unwrap()["reason"], "cancelled");
        idle(&h).await;
        within("the provider to be let go", h.fake.wait_all_closed()).await;
        assert_eq!(h.ctx().agent.runs().tapes(), 0, "{}", how);
        assert_eq!(h.ctx().agent.slots().open(), 0, "{}", how);
    }
}

#[tokio::test]
async fn a_question_of_a_session_that_ended_meanwhile_asks_no_model() {
    for (how, end) in ENDS {
        for held in [false, true] {
            let h = harness(vec![Reply::Text(vec!["Hi."])]).await;
            let id = h.browser_session().to_string();
            let ends = move |app: &AppState| end(app, &id);
            match held {
                false => meanwhile(&h, ends, |_| {}),
                true => meanwhile(&h, |_| {}, ends),
            }
            let ask = json!({"message": "hi"});
            let (s, v) = h.json("POST", "/agent/api/chat/stream", Some(ask)).await;
            assert!(s.is_client_error(), "{} ({}): {} {}", how, held, s, v);
            assert!(h.fake.sent().is_empty(), "{}", how);
            assert_eq!(messages_stored(&h), 0, "{}", how);
            assert_eq!(h.ctx().agent.runs().tapes(), 0, "{}", how);
            if how == "a sign-out of this session only" {
                assert_eq!(
                    (s, v["message"].as_str()),
                    (StatusCode::UNAUTHORIZED, Some("Not authenticated"))
                );
                let conn = h.ctx().sqlite.conn().unwrap();
                let chats: i64 = conn
                    .query_row("SELECT COUNT(*) FROM ag_conversation", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(chats, 0, "no empty chat is left");
            }
        }
    }
}

/// The card is not used up either: whoever signs in next can decide.
#[tokio::test]
async fn an_approval_of_a_session_that_ended_meanwhile_is_not_taken_up() {
    for (how, end) in ENDS {
        for held in [false, true] {
            let (h, conv, approve) = with_a_card().await;
            let id = h.browser_session().to_string();
            let ends = move |app: &AppState| end(app, &id);
            match held {
                false => meanwhile(&h, ends, |_| {}),
                true => meanwhile(&h, |_| {}, ends),
            }
            let run = approve["run_id"].clone();
            let (s, v) = h
                .json("POST", "/agent/api/chat/confirm", Some(approve))
                .await;
            assert!(s.is_client_error(), "{} ({}): {} {}", how, held, s, v);
            idle(&h).await;
            assert!(!sent(&run), "{}: an order was sent", how);
            assert_eq!(h.fake.sent().len(), 1, "{}: the run went on", how);
            if how != "an account reset" {
                assert_eq!(cards(&h, conv), 1, "{}: the card is used up", how);
            }
        }
    }
}

/// Approved, and the tool still checks the order when the session ends.
#[tokio::test]
async fn an_approved_order_is_not_sent_once_its_session_has_ended() {
    let (h, _, approve) = with_a_card().await;
    let run = approve["run_id"].clone();
    let (s, _, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert!(sent(&run), "with its session signed in it is sent");
    for (how, end) in ENDS {
        let (h, _, approve) = with_a_card().await;
        let run = approve["run_id"].clone();
        let resp = crate::server::app(h.ctx().clone())
            .oneshot(h.request("POST", "/agent/api/chat/confirm", Some(approve)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let mut body = resp.into_body();
        let mut text = String::new();
        while !text.contains("tool_start") {
            let chunk = body.frame().await.unwrap().unwrap().into_data().unwrap();
            text.push_str(&String::from_utf8_lossy(&chunk));
        }
        end(h.ctx(), h.browser_session());
        idle(&h).await;
        assert!(!sent(&run), "{}: an order was sent", how);
        assert_eq!(h.fake.sent().len(), 1, "{}: the run went on", how);
        assert_eq!(rest(body).await.last().unwrap()["reason"], "cancelled");
    }
}

/// Reads how many sessions are signed in when the answers are stopped.
struct AtStop {
    app: Weak<AppState>,
    signed_in: Arc<Mutex<Vec<usize>>>,
}

impl PlanSignIn for AtStop {
    fn is_authorised(&self, app: &AppState) -> bool {
        NoPlanSignIn.is_authorised(app)
    }
    fn ensure_ready(&self, app: &AppState) -> Result<(), String> {
        NoPlanSignIn.ensure_ready(app)
    }
    fn credentials(&self, app: &Arc<AppState>) -> Arc<dyn ProviderCredentials> {
        NoPlanSignIn.credentials(app)
    }
    fn stop(&self) {
        if let Some(app) = self.app.upgrade() {
            self.signed_in
                .lock()
                .push(app.sessions.authenticated_count());
        }
    }
}

/// No question may begin behind the stops of a sign-out, a fresh start or a
/// reset, each of which goes on for seconds after them.
#[tokio::test]
async fn the_sessions_end_before_the_answers_are_stopped() {
    for how in ["sign-out", "fresh start", "reset"] {
        let h = harness(vec![]).await;
        let signed_in = Arc::new(Mutex::new(Vec::new()));
        h.ctx().agent.set_plan(Arc::new(AtStop {
            app: Arc::downgrade(h.ctx()),
            signed_in: signed_in.clone(),
        }));
        assert_eq!(h.ctx().sessions.authenticated_count(), 1);
        match how {
            "sign-out" => AuthService::lock_everything(h.ctx()).await,
            "reset" => AuthService::reset_account_everywhere(h.ctx())
                .await
                .unwrap(),
            _ => AuthService::start_fresh_everywhere(h.ctx(), NEW, NEW)
                .await
                .unwrap(),
        }
        assert_eq!(*signed_in.lock(), [0], "{}", how);
    }
}

/// A question that begins at the very moment its session ends is refused or
/// stopped, never missed.
#[test]
fn a_question_and_the_end_of_its_session_never_miss_each_other() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (sessions, turns) = (
        Arc::new(WebSessionStore::new()),
        Arc::new(LiveTurns::default()),
    );
    let told = turns.clone();
    sessions.on_ended(move |ids| told.sessions_ended(ids));
    let now = chrono::Utc::now();
    for i in 0..500 {
        let s = sessions.create(now);
        sessions.update(&s.id, |x| x.user = Some(USER.into()));
        let start = Arc::new(Barrier::new(2));
        let ends = std::thread::spawn({
            let (sessions, start, id) = (sessions.clone(), start.clone(), s.id.clone());
            move || {
                start.wait();
                sessions.remove(&id);
            }
        });
        start.wait();
        let begun = runtime.block_on(turns.begin(Ask {
            conversation: i,
            run_id: "r",
            session: &s.id,
            signed_in: &|| sessions.is_signed_in(&s.id, now),
            goes_on: true,
        }));
        ends.join().unwrap();
        if let Ok(a) = &begun {
            assert!(a.turn().cancel_token().is_cancelled(), "round {}", i);
        }
    }
}
