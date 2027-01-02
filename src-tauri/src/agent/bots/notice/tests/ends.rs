//! What ends a pass, and that nothing is kept after it: the end of its
//! session, its chat's end or edit, the switch, a lock and a quit.

use super::super::store::{keep, unread, Found};
use super::*;
use crate::state::AppState;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{sleep, Instant};
use tokio_util::sync::CancellationToken;

/// A pass whose model has begun to answer and is held there.
struct Held {
    chat: Chat,
    go_on: Arc<Notify>,
    pass: tokio::task::JoinHandle<()>,
}

async fn held(h: &Harness, bot: Option<i64>) -> Held {
    let go_on = Arc::new(Notify::new());
    let rest = Box::new(lists(json!([uses_zerodha()])));
    h.fake
        .push(Reply::Held("One moment. ", go_on.clone(), rest));
    let chat = chat_with(h, bot, &SAID);
    let before = asked(h);
    let begun = begin(h.ctx(), &caller(h), chat.clone()).expect("a pass");
    let pass = tokio::spawn(begun.run());
    within(
        "the model to be asked",
        h.fake.wait_for_requests(before + 1),
    )
    .await;
    Held { chat, go_on, pass }
}

type End = fn(&AppState, &Harness);

#[tokio::test]
async fn it_ends_with_its_session_at_a_lock_and_at_a_quit() {
    let ends: [(&str, End); 3] = [
        ("the session ended", |app, h| {
            app.sessions.remove(h.browser_session());
        }),
        ("a sign-out of every browser", |app, _| app.sessions.clear()),
        ("a lock or a quit", |app, _| {
            app.agent.stop_all();
        }),
    ];
    for (why, end) in ends {
        let h = noticing(vec![]).await;
        let held = held(&h, None).await;
        end(h.ctx(), &h);
        within(why, held.pass).await.unwrap();
        within("the call to be dropped", h.fake.wait_all_closed()).await;
        assert_eq!(notes(&h), "", "{}", why);
        assert!(h.ctx().agent.folds().is_idle(), "{}", why);
    }
}

#[tokio::test]
async fn none_begins_for_a_session_that_has_ended() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let chat = chat_with(&h, None, &SAID);
    h.ctx().sessions.clear();
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 0);
}

/// Nothing is marked read or kept once the pass is stopped, however far it had
/// come. The messages are there for the next one.
#[tokio::test]
async fn a_pass_that_was_stopped_writes_nothing() {
    let h = noticing(vec![]).await;
    let (app, chat) = (h.ctx(), chat_with(&h, None, &SAID));
    let (goes_on, stopped) = (CancellationToken::new(), CancellationToken::new());
    stopped.cancel();
    let none = unread(app, &chat, &stopped).unwrap();
    assert!(matches!(none, Found::Nothing));
    let items = super::super::read::parse(&json!([uses_zerodha()]).to_string());
    for (stop, kept) in [(&stopped, 0), (&goes_on, 1)] {
        let Found::Unread(found) = unread(app, &chat, &goes_on).unwrap() else {
            panic!("there is something to read");
        };
        assert_eq!(keep(app, &chat, &found, &items, stop).unwrap(), kept);
        assert_eq!(notes(&h).is_empty(), kept == 0);
    }
}

/// The app quits while a pass stores what its model call cost: the Agent is
/// finished once that is stored, and not before. Nothing is kept after it.
#[tokio::test]
async fn a_quit_waits_for_what_a_pass_is_storing_and_nothing_is_kept() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let (app, chat) = (h.ctx().clone(), chat_with(&h, None, &SAID));
    within("the app's own work", async {
        // What the start tidies would wait for the write below too.
        app.agent.unattended().tidied.notified().await;
        while app.blocking_count() > 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    // Every write waits for this one.
    let writer = app.sqlite.conn().unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let pass = tokio::spawn(begin(&app, &caller(&h), chat).expect("a pass").run());
    within("the model to be asked", h.fake.wait_for_requests(1)).await;
    within("its answer to be booked", async {
        while app.blocking_count() == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;

    app.agent.stop_all();
    let quitting = app.clone();
    let quit = tokio::spawn(async move {
        let deadline = Instant::now() + Duration::from_secs(15);
        quitting.agent.finish(deadline).await
    });
    sleep(Duration::from_millis(100)).await;
    assert!(!quit.is_finished(), "its write is on the way");
    writer.execute_batch("ROLLBACK").unwrap();
    within("the quit", quit).await.unwrap();
    assert!(app.agent.folds().is_idle());
    // Read before anything else runs. The pool itself may be at work: the
    // Agent's clock and its watches look at the database at their own times.
    let sql = "SELECT COUNT(*) FROM ag_usage WHERE kind = 'memory'";
    let booked: i64 = writer.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(booked, 1, "what it was storing is stored by then");
    within("the pass", pass).await.unwrap();
    assert_eq!(notes(&h), "");
    assert_eq!(journal(&h, "spend").await[0]["kind"], "memory");
}

#[tokio::test]
async fn it_ends_when_its_chat_is_deleted() {
    let h = noticing(vec![]).await;
    let held = held(&h, None).await;
    let path = format!("/agent/api/conversations/{}", held.chat.id);
    let (s, _) = h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK);
    within("the pass to end", held.pass).await.unwrap();
    assert_eq!(notes(&h), "");
}

/// An edited message is no longer what the trader says. What replaces it is
/// read by the next pass, whatever id it is given.
#[tokio::test]
async fn it_ends_when_its_chat_is_edited_and_what_follows_is_read() {
    let h = noticing(vec![]).await;
    let held = held(&h, None).await;
    let chat = held.chat.clone();
    let newest = |h: &Harness| -> i64 {
        let conn = h.ctx().sqlite.conn().unwrap();
        conn.query_row("SELECT MAX(id) FROM ag_message", [], |r| r.get(0))
            .unwrap()
    };
    let edit = |from: i64| format!("/agent/api/conversations/{}/messages/{}", chat.id, from);
    let (s, v) = h.json("DELETE", &edit(newest(&h) - 1), None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    within("the pass to end", held.pass).await.unwrap();
    assert_eq!(notes(&h), "");

    // Read to the end, then the last six are asked again.
    h.fake.push(lists(json!([])));
    says(&h, chat.id, &[SAID[5]]);
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 2);
    let (s, v) = h.json("DELETE", &edit(newest(&h) - 11), None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    says(&h, chat.id, &SAID);
    h.fake.push(lists(json!([uses_zerodha()])));
    pass(&h, &chat).await;
    assert!(notes(&h).ends_with(ZERODHA));
}

/// Its bot is deleted, or the trader switches noticing off, while the model
/// answers: the chat is the built-in bot's then, and nothing is kept by it.
#[tokio::test]
async fn what_changes_while_the_model_answers_holds() {
    for bot_goes in [true, false] {
        let h = noticing(vec![]).await;
        let bot = made(&h, "Scalper");
        let held = held(&h, Some(bot)).await;
        if bot_goes {
            let (s, v) = h
                .json("DELETE", &format!("/agent/api/bots/{}", bot), None)
                .await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        } else {
            switch(&h, false).await;
        }
        held.go_on.notify_one();
        within("the pass to end", held.pass).await.unwrap();
        assert_eq!(notes(&h), "");
        assert_eq!(memory_of(&h, Some(bot)).notes, "");
        // Nor is the chat marked as read, for whoever answers it next.
        let conn = h.ctx().sqlite.conn().unwrap();
        let read: Option<i64> = conn
            .query_row(
                "SELECT noticed_through FROM ag_conversation WHERE id = ?1",
                [held.chat.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(read, None);
    }
}

/// A second answer in the same chat starts no second pass.
#[tokio::test]
async fn a_chat_has_one_pass_at_a_time() {
    let h = noticing(vec![]).await;
    let held = held(&h, None).await;
    pass(&h, &held.chat).await;
    assert_eq!(asked(&h), 1);
    held.go_on.notify_one();
    within("the pass to end", held.pass).await.unwrap();
    assert!(notes(&h).ends_with(ZERODHA));
}
