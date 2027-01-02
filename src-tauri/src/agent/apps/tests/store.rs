//! What is kept of the pages (the web's `TestKeptPages`), its bounds, and
//! when it goes.

use super::super::store::*;
use super::{page, URL};
use crate::agent::conversations::store as chats;
use crate::state::testing::{build, TestCtx};
use serde_json::{json, Value};
use std::time::{Duration, SystemTime};

struct Desk {
    t: TestCtx,
    chat: i64,
}

fn desk() -> Desk {
    let t = build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    let chat = chat(&t);
    Desk { t, chat }
}

fn chat(t: &TestCtx) -> i64 {
    let conn = t.ctx.sqlite.conn().unwrap();
    let made = chats::create_conversation(&conn, "trader", None, "chat", t.ctx.now());
    made.unwrap().id
}

fn given(id: i64) -> Value {
    json!({"input": {"id": id}, "result": {"content": []}})
}

impl Desk {
    fn keep(&self, page: &KeptPage, call: &Value) -> Option<Names> {
        keep(&self.t.ctx, self.chat, page, call).unwrap()
    }

    fn files(&self, chat: i64) -> Vec<String> {
        let inside = std::fs::read_dir(folder(&self.t.ctx.data_dir, chat));
        let mut names: Vec<String> = inside
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn rows(&self) -> i64 {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        conn.query_row("SELECT COUNT(*) FROM ag_app", [], |r| r.get(0))
            .unwrap()
    }

    fn set(&self, sql: &str) {
        self.t
            .ctx
            .sqlite
            .conn()
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
}

#[tokio::test]
async fn a_page_is_kept_once_for_its_chat_and_found_by_its_digest() {
    let d = desk();
    let app = &d.t.ctx;
    let first = d.keep(&page(&[], &[]), &given(1)).unwrap();
    let second = d.keep(&page(&[], &[]), &given(2)).unwrap();
    assert_eq!(first.page, second.page);
    assert_ne!(first.call, second.call);
    assert_eq!(d.files(d.chat).len(), 3, "one page and two calls");
    let found = super::super::store::page(app, d.chat, &first.page).unwrap();
    assert_eq!(found.unwrap(), page(&[], &[]));
    assert_eq!(call(app, d.chat, &second.call).unwrap().unwrap(), given(2));

    // Another connector's, or one from another address, is its own.
    let other = KeptPage {
        server: "other".into(),
        ..page(&[], &[])
    };
    let moved = KeptPage {
        origin: origin_of("https://192.0.2.31/mcp"),
        ..page(&[], &[])
    };
    let names = [other, moved].map(|p| d.keep(&p, &given(1)).unwrap().page);
    assert!(names[0] != names[1] && !names.contains(&first.page));
    assert_ne!(origin_of(URL), origin_of("https://192.0.2.31/mcp"));

    // Nothing is found by what is no digest of its kind, or in another chat.
    let elsewhere = chat(&d.t);
    for (chat, digest) in [
        (d.chat, first.call.as_str()),
        (d.chat, "../../openalgo"),
        (d.chat, ""),
        (elsewhere, first.page.as_str()),
    ] {
        let found = super::super::store::page(app, chat, digest).unwrap();
        assert!(found.is_none(), "{} in {}", digest, chat);
    }
    assert!(!is_digest(&first.page.to_uppercase()) && is_digest(&first.page));
}

/// The owner of the data folder alone reads it.
#[cfg(unix)]
#[tokio::test]
async fn what_is_kept_is_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = desk();
    d.keep(&page(&[], &[]), &given(1)).unwrap();
    let inside = folder(&d.t.ctx.data_dir, d.chat);
    let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode(&root(&d.t.ctx.data_dir)), mode(&inside)),
        (0o700, 0o700)
    );
    for name in d.files(d.chat) {
        assert_eq!(mode(&inside.join(name)), 0o600);
    }
}

#[tokio::test]
async fn a_chat_keeps_so_many_and_leaves_nothing_of_one_more() {
    let d = desk();
    for n in 0..MAX_PAGES {
        let one = KeptPage {
            uri: format!("ui://draw/{n}"),
            ..page(&[], &[])
        };
        assert!(d.keep(&one, &given(0)).is_some());
    }
    let before = d.files(d.chat);
    let more = KeptPage {
        uri: "ui://draw/more".into(),
        ..page(&[], &[])
    };
    assert!(d.keep(&more, &given(1)).is_none());
    assert_eq!(d.files(d.chat), before);
    // One it has is still shown again, with another call.
    let had = KeptPage {
        uri: "ui://draw/0".into(),
        ..page(&[], &[])
    };
    assert!(d.keep(&had, &given(1)).is_some());

    d.set(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {MAX_CALLS})
         INSERT OR IGNORE INTO ag_app SELECT {}, 'call', 'filled' || i, 1, '2999-01-01' FROM n",
        d.chat
    ));
    assert!(d.keep(&had, &given(2)).is_none(), "the calls are full");
}

/// A chat that is gone keeps nothing, not even its folder.
#[tokio::test]
async fn nothing_is_kept_for_a_chat_that_is_gone() {
    let d = desk();
    assert!(keep(&d.t.ctx, 4711, &page(&[], &[]), &given(1))
        .unwrap()
        .is_none());
    assert!(!folder(&d.t.ctx.data_dir, 4711).exists());
}

/// Every chat together: the oldest goes, and never what was just kept.
#[tokio::test]
async fn the_oldest_goes_when_all_of_it_is_too_much() {
    let d = desk();
    let old = d.keep(&page(&[], &[]), &given(1)).unwrap();
    let most = MAX_BYTES;
    d.set(&format!(
        "UPDATE ag_app SET bytes = {most}, shown_at = '2999-01-01 00:00:00'"
    ));
    let second = Desk {
        chat: chat(&d.t),
        t: d.t,
    };
    let new = second.keep(&page(&[], &[]), &given(2)).unwrap();
    let app = &second.t.ctx;
    let first_chat = second.chat - 1;
    assert!(super::super::store::page(app, first_chat, &old.page)
        .unwrap()
        .is_none());
    assert!(second.files(first_chat).is_empty());
    assert!(super::super::store::page(app, second.chat, &new.page)
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn one_no_answer_showed_for_long_is_not_sent_and_goes() {
    let d = desk();
    let names = d.keep(&page(&[], &[]), &given(1)).unwrap();
    d.set("UPDATE ag_app SET shown_at = '2001-01-01 00:00:00'");
    let app = &d.t.ctx;
    assert!(super::super::store::page(app, d.chat, &names.page)
        .unwrap()
        .is_none());
    assert!(call(app, d.chat, &names.call).unwrap().is_none());
    sweep(app, SystemTime::now() + Duration::from_secs(5)).unwrap();
    assert_eq!((d.rows(), d.files(d.chat).len()), (0, 0));

    // One that is shown again counts from then.
    let names = d.keep(&page(&[], &[]), &given(1)).unwrap();
    d.set("UPDATE ag_app SET shown_at = '2001-01-01 00:00:00'");
    d.keep(&page(&[], &[]), &given(1)).unwrap();
    assert!(super::super::store::page(app, d.chat, &names.page)
        .unwrap()
        .is_some());
}

/// What a stop in the middle leaves behind goes at the next start, and what a
/// running answer just wrote stays.
#[tokio::test]
async fn a_start_tidies_what_a_stop_left() {
    let d = desk();
    let app = &d.t.ctx;
    let names = d.keep(&page(&[], &[]), &given(1)).unwrap();
    let inside = folder(&app.data_dir, d.chat);
    let stray = inside.join("page-stray.json");
    std::fs::write(&stray, "{}").unwrap();
    std::fs::remove_file(inside.join(format!("call-{}.json", names.call))).unwrap();
    sweep(app, SystemTime::UNIX_EPOCH).unwrap();
    assert!(stray.exists(), "written since the start");
    sweep(app, SystemTime::now() + Duration::from_secs(5)).unwrap();
    assert!(!stray.exists());
    assert_eq!(d.files(d.chat), [format!("page-{}.json", names.page)]);
    assert_eq!(d.rows(), 1, "a row with no file goes");
}

/// The folder an answer has just made for its page is empty for a moment.
#[tokio::test]
async fn a_start_takes_no_folder_from_an_answer_that_is_writing() {
    let d = desk();
    let app = d.t.ctx.clone();
    let inside = folder(&app.data_dir, d.chat);
    let writing = app.agent.apps().writing.lock();
    std::fs::create_dir_all(&inside).unwrap();
    let (at, tidying) = (SystemTime::now() + Duration::from_secs(5), app.clone());
    let tidying = std::thread::spawn(move || sweep(&tidying, at).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    assert!(inside.is_dir());
    drop(writing);
    tidying.join().unwrap();
    assert!(!inside.is_dir(), "an empty one goes");
}

#[tokio::test]
async fn it_goes_with_its_chat() {
    let d = desk();
    let other = chat(&d.t);
    d.keep(&page(&[], &[]), &given(1)).unwrap();
    keep(&d.t.ctx, other, &page(&[], &[]), &given(1))
        .unwrap()
        .unwrap();
    let conn = d.t.ctx.sqlite.conn().unwrap();
    forget_chat(&conn, d.chat).unwrap();
    drop(conn);
    d.t.ctx.agent.apps().forget_chat(&d.t.ctx, d.chat);
    assert!(!folder(&d.t.ctx.data_dir, d.chat).exists());
    assert_eq!((d.rows(), d.files(other).len()), (2, 2));
}

/// A file brings none, and holds none: what a stored step says of a page is
/// left out.
#[tokio::test]
async fn a_step_is_exported_without_its_page() {
    let steps =
        json!([{"id": "c1", "name": "call_mcp_tool", "app": {"page": "a"}}, "x", {"id": "c2"}]);
    let left = json!([{"id": "c1", "name": "call_mcp_tool"}, "x", {"id": "c2"}]);
    assert_eq!(without_pages(&steps), left);
    assert_eq!(without_pages(&json!("none")), json!("none"));
}
