//! What a connector made for an answer, sent to the app the answer goes to
//! (the web's `TestChatApps` in `test/test_agent_inline_media.py` and the files
//! of `test/test_agent_chat_app_guards.py`): only what the chat keeps, only
//! where the answer goes, and nothing once the pairing, the sign-in or the
//! chat is gone.

use super::*;
use crate::agent::chat::tests::Harness;
use crate::agent::chat_apps::tests::own_bots::{
    discord_says, one, typed, OwnBots, DIRECT, PICKED, SERVER, SLACK_PLACE, SLACK_SAYS, TRADER,
};
use crate::agent::chat_apps::tests::telegram_kit::Telegram;
use crate::agent::chat_apps::tests::whatsapp_kit::WhatsApp;
use crate::agent::chat_apps::{pairing, store as pairings};
use crate::agent::conversations::store::create_conversation;
use crate::agent::mcp::adding;
use crate::agent::mcp::testing::{answer_for_all, FakeClock, FakeServer};
use crate::agent::media::found::{by_name, Found, Source};
use crate::agent::media::store as media;
use crate::agent::testing::Reply;
use crate::session::of_the_app;
use axum::http::StatusCode;
use base64::Engine;
use serde_json::json;
use std::time::Duration;

const MB: u64 = 1024 * 1024;
const PLACE_ASKED: &str = "POST /slack/files.getUploadURLExternal";
const SHARED: &str = "POST /slack/files.completeUploadExternal";

/// A picture, and another one for another `n`.
fn png(n: u8) -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n".as_slice(), &[n; 200]].concat()
}

fn mp4() -> Vec<u8> {
    [b"\0\0\0\x18ftypmp42".as_slice(), &[0; 200]].concat()
}

/// The bot asks the trader's connector for a picture, then says this.
fn draws(text: &'static str) -> Vec<Reply> {
    let call = json!({"server": "acme", "tool": "draw", "arguments": {}});
    let call = ("c1", "call_mcp_tool", call.to_string());
    vec![Reply::Calls(vec![call]), Reply::Text(vec![text])]
}

/// The trader's connector "Acme", which answers every call with a picture.
async fn acme(h: &Harness) {
    let data = base64::engine::general_purpose::STANDARD.encode(png(1));
    let picture = json!({"type": "image", "data": data, "mimeType": "image/png"});
    let server = Arc::new(FakeServer::default());
    *server.tools.lock() = vec![json!({
        "name": "draw",
        "description": "Draws the day.",
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": {"readOnlyHint": true},
    })];
    *server.call_result.lock() = json!({"content": [picture]});
    let clock = Arc::new(FakeClock::default());
    answer_for_all(h.ctx().agent.mcp(), &server, &clock);
    let form = json!({
        "title": "Acme", "url": "https://192.0.2.10/mcp", "description": "Pictures.",
        "use_for": "pictures of the day", "auth_method": "none",
    });
    let added = adding::add(h.ctx(), form.as_object().unwrap()).await;
    assert_eq!(added.unwrap(), "acme");
}

/// A chat of `user`'s.
fn chat_of(h: &Harness, user: &str) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    let made = create_conversation(&conn, user, None, "chat", h.ctx().now());
    made.unwrap().id
}

/// `chat` keeps a file, as an answer of a connector puts it there; its id.
async fn keeps(h: &Harness, chat: i64, mime: &str, bytes: Vec<u8>, alt: &str) -> String {
    let found = Found {
        media: by_name(mime).unwrap(),
        source: Source::Bytes(bytes),
    };
    let kept = h.ctx().agent.media();
    let shown = kept.keep(h.ctx(), chat, &[found], |_| alt.into()).await;
    let item = shown.items[0].to_json();
    item["id"].as_str().unwrap().into()
}

/// The kept file has so many bytes.
fn grows(h: &Harness, chat: i64, id: &str, bytes: u64) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let kept = media::find(&conn, chat, id).unwrap().unwrap();
    let path = kept.path(&h.ctx().data_dir, chat);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_len(bytes).unwrap();
}

/// An answer of `chat` that shows these, as its frames say it.
fn files(chat: i64, ids: &[&str]) -> Files {
    let mut files = Files::default();
    files.are_of(&WireId::Number(chat));
    let items: Vec<Value> = ids
        .iter()
        .map(|id| json!({"id": id, "state": "ready"}))
        .collect();
    files.add(&items);
    files
}

/// An answer on its way to the trader's account in `app`.
async fn turn(h: &Harness, app: ChannelName) -> Turn {
    let paired = pairings::in_app(&h.ctx().sqlite.conn().unwrap(), "trader", app);
    let account = paired.unwrap().unwrap().account;
    let pairing = pairing::of(h.ctx(), &account).await.unwrap().unwrap();
    let (session, user) = of_the_app(h.ctx()).unwrap();
    Turn {
        account,
        pairing: pairing.id,
        user,
        session,
    }
}

async fn telegram(script: Vec<Reply>) -> Telegram {
    let t = Telegram::new(script).await;
    t.pair().await;
    t
}

async fn slack(script: Vec<Reply>) -> OwnBots {
    let b = OwnBots::new(script).await;
    b.connect("slack").await;
    b.pair_slack().await;
    b
}

async fn discord(script: Vec<Reply>) -> OwnBots {
    let b = OwnBots::new(script).await;
    b.connect("discord").await;
    b.pair_discord().await;
    b
}

/// Every chat of the trader's is deleted, as the page does it.
async fn deletes_the_chats(h: &Harness) {
    let (_, listed) = h.json("GET", "/agent/api/conversations", None).await;
    let listed = listed["data"].as_array().unwrap().clone();
    assert!(!listed.is_empty());
    for chat in listed {
        let path = format!("/agent/api/conversations/{}", chat["id"]);
        assert_eq!(h.json("DELETE", &path, None).await.0, StatusCode::OK);
    }
}

/// The web's `test_the_answer_comes_first_then_the_kept_media_of_its_own_chat`
/// and `test_telegram_sends_a_photo_and_a_video`.
#[tokio::test]
async fn a_picture_a_connector_made_follows_the_words_in_telegram() {
    let t = telegram(draws("Here is the day.")).await;
    acme(&t.h).await;
    t.says("Draw my day").await;
    let sent = t.fake.asked("sendPhoto", 1).await;
    assert_eq!(t.fake.texts()[1..], ["Here is the day."]);
    assert_eq!(t.fake.sent()[1..], ["sendMessage", "sendPhoto"]);
    let form = sent[0]["file"].as_str().unwrap();
    for part in [
        "name=\"photo\"; filename=\"openalgo-image-",
        ".png\"",
        "Content-Type: image/png",
        "Image from Acme",
    ] {
        assert!(form.contains(part), "{}: {}", part, form);
    }
    // No address of anybody's: not the connector's, and not OpenAlgo's own.
    for address in ["192.0.2.10", "/agent/api", "127.0.0.1"] {
        assert!(!form.contains(address), "{}", address);
    }
    t.settled().await;
    assert_eq!(t.fake.sent().len(), 3, "{:?}", t.fake.sent());
}

/// The web's `test_a_file_is_uploaded_and_its_description_sent_escaped`.
#[tokio::test]
async fn slack_gets_a_file_at_an_address_of_its_own() {
    let b = slack(draws("Here is the day.")).await;
    acme(&b.h).await;
    b.says_in_slack("Draw my day").await;
    let shared = b.fake.asked(SHARED, 1).await.remove(0);
    b.fake.asked(SLACK_SAYS, 3).await;
    let all = b.fake.all();
    let from = all
        .iter()
        .position(|a| a.body["text"] == "Here is the day.");
    let after: Vec<&str> = all[from.unwrap()..]
        .iter()
        .map(|a| a.what.as_str())
        .collect();
    let put = format!("POST {}", SLACK_PLACE);
    let steps = [SLACK_SAYS, PLACE_ASKED, put.as_str(), SHARED, SLACK_SAYS];
    assert_eq!(after, steps);

    let asked = b.fake.of(PLACE_ASKED).remove(0);
    let form = asked.body.as_str().unwrap();
    assert!(form.starts_with("filename=openalgo-image-"), "{}", form);
    assert!(form.contains("&length=208&"), "{}", form);
    let bytes = b.fake.of(&put).remove(0);
    assert_eq!(bytes.with, "", "the token stays with Slack's own API");
    assert!(bytes.body.as_str().unwrap().contains("filename=\"openalgo"));
    assert_eq!(
        (&shared["channel_id"], &shared["files"][0]["id"]),
        (&json!("D1"), &json!("F1"))
    );
    assert_eq!(
        b.fake.of(SLACK_SAYS).pop().unwrap().body["text"],
        "Image from Acme"
    );
}

/// SECURITY: what the chat keeps is written to no address but Slack's own.
#[tokio::test]
async fn slack_gets_no_file_at_an_address_of_anybody_elses() {
    let b = slack(vec![]).await;
    let chat = chat_of(&b.h, "trader");
    let id = keeps(&b.h, chat, "image/png", png(1), "The day").await;
    let usual = b.fake.file_place().replace("127.0.0.1", "localhost");
    let another = json!({"ok": true, "upload_url": usual, "file_id": "F1"});
    b.fake.next(PLACE_ASKED, 200, another);
    let turn = turn(&b.h, ChannelName::Slack).await;
    turn.send_files(b.h.ctx(), &files(chat, &[&id])).await;
    assert!(b.fake.of(&format!("POST {}", SLACK_PLACE)).is_empty());
    assert!(b.fake.of(SHARED).is_empty());
    let told = b.fake.of(SLACK_SAYS).pop().unwrap();
    assert_eq!(told.body["text"], NOT_SENT);
}

/// It goes where the words of the answer go: the direct message, or the
/// server channel the trader asked in, and nowhere else.
#[tokio::test]
async fn discord_gets_a_file_where_the_answer_goes() {
    let script = [draws("Here."), draws("There.")].into_iter().flatten();
    let b = discord(script.collect()).await;
    acme(&b.h).await;
    b.fake.sends(&typed(TRADER, DIRECT, "Draw my day"));
    let sent = b.fake.asked(&discord_says(DIRECT), 3).await;
    assert_eq!(sent[1]["content"], "Here.");
    let form = sent[2].as_str().unwrap();
    for part in [
        "name=\"files[0]\"; filename=\"openalgo-image-",
        "\"content\":\"Image from Acme\"",
        "\"allowed_mentions\":{\"parse\":[]}",
        "\"flags\":4",
    ] {
        assert!(form.contains(part), "{}: {}", part, form);
    }
    b.settled(ChannelName::Discord).await;

    let opened = b.fake.sockets().0;
    let to = json!({"channel_id": PICKED});
    let (s, v) = b.h.json("PATCH", &one("discord"), Some(to)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    b.fake.opened(opened + 1).await;
    b.connected("discord").await;
    let mut said = typed(TRADER, PICKED, "And now");
    said["d"]["guild_id"] = json!(SERVER);
    b.fake.sends(&said);
    let sent = b.fake.asked(&discord_says(PICKED), 2).await;
    assert_eq!(sent[0]["content"], "There.");
    assert!(sent[1].as_str().unwrap().contains("filename=\"openalgo"));
    b.settled(ChannelName::Discord).await;
    assert_eq!(b.fake.of(&discord_says(DIRECT)).len(), 3);
}

/// The web's `test_whatsapp_sends_an_image_and_a_video_as_a_document`, as far
/// as the client.
#[tokio::test]
async fn whatsapp_gets_a_file_in_the_chat_with_oneself() {
    let w = WhatsApp::on(draws("Here is the day.")).await;
    acme(&w.h).await;
    w.says("Draw my day").await;
    assert_eq!(w.phone.told(1).await, ["Here is the day."]);
    w.phone.uploads(1).await;
    w.settled().await;
    let (name, mime, bytes, said) = w.phone.files().remove(0);
    assert!(name.starts_with("openalgo-image-") && name.ends_with(".png"));
    assert_eq!(
        (mime.as_str(), bytes, said.as_str()),
        ("image/png", 208, "Image from Acme")
    );
}

/// The web's `test_telegram_sends_a_large_image_as_a_file`; and what it does
/// not take as what it is, it takes as a document.
#[tokio::test]
async fn telegram_gets_a_document_where_it_takes_nothing_else() {
    let t = telegram(vec![]).await;
    let chat = chat_of(&t.h, "trader");
    let large = keeps(&t.h, chat, "image/png", png(1), "Large").await;
    grows(&t.h, chat, &large, 10 * MB + 1);
    let odd = keeps(&t.h, chat, "image/png", png(2), "Odd").await;
    let clip = keeps(&t.h, chat, "video/mp4", mp4(), "A clip").await;
    t.fake.refuses("sendPhoto").notify_one();
    let turn = turn(&t.h, ChannelName::Telegram).await;
    turn.send_files(t.h.ctx(), &files(chat, &[&large, &odd, &clip]))
        .await;
    assert_eq!(
        t.fake.sent()[1..],
        ["sendDocument", "sendPhoto", "sendDocument", "sendVideo"]
    );
}

/// What an app does not take is said, with where it is, and not read.
#[tokio::test]
async fn a_file_an_app_does_not_take_is_said() {
    let b = discord(vec![]).await;
    let chat = chat_of(&b.h, "trader");
    let id = keeps(&b.h, chat, "video/mp4", mp4(), "A clip").await;
    grows(&b.h, chat, &id, 10 * MB + 1);
    let turn = turn(&b.h, ChannelName::Discord).await;
    turn.send_files(b.h.ctx(), &files(chat, &[&id])).await;
    let sent = b.fake.of(&discord_says(DIRECT));
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].body["content"],
        "This video is larger than the 10 MB that can be sent to Discord. It is in the chat in \
         OpenAlgo."
    );
    for (app, most) in [
        (ChannelName::Telegram, 50),
        (ChannelName::WhatsApp, 50),
        (ChannelName::Slack, 50),
        (ChannelName::Discord, 10),
    ] {
        assert_eq!(largest_file(app), most * MB, "{:?}", app);
    }
}

/// An app that fails is told of as the web does, and the answer's other files
/// still go; beyond four, where the rest is.
#[tokio::test]
async fn no_more_than_four_files_are_sent() {
    let b = discord(vec![]).await;
    let chat = chat_of(&b.h, "trader");
    let mut ids = Vec::new();
    for n in 1..=6 {
        ids.push(keeps(&b.h, chat, "image/png", png(n), "The day").await);
    }
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let refused = json!({"message": "Missing Permissions"});
    b.fake.next(&discord_says(DIRECT), 403, refused);
    let turn = turn(&b.h, ChannelName::Discord).await;
    turn.send_files(b.h.ctx(), &files(chat, &ids)).await;
    let sent = b.fake.of(&discord_says(DIRECT)).split_off(1);
    assert_eq!(sent.len(), 6, "four files and two lines");
    assert!(sent[..4].iter().all(|a| a.body.is_string()));
    assert_eq!(
        (&sent[4].body["content"], &sent[5].body["content"]),
        (&json!(NOT_SENT), &json!(MORE))
    );
}

/// SECURITY: an id reaches a file of the answer's own chat and of no other,
/// and a chat is the one of the trader who asked.
#[tokio::test]
async fn a_file_of_another_chat_is_never_sent() {
    let b = discord(vec![]).await;
    let (mine, other) = (chat_of(&b.h, "trader"), chat_of(&b.h, "trader"));
    let theirs = chat_of(&b.h, "somebody");
    let turn = turn(&b.h, ChannelName::Discord).await;
    let of_other = keeps(&b.h, other, "image/png", png(1), "The day").await;
    turn.send_files(b.h.ctx(), &files(mine, &[&of_other])).await;
    let of_theirs = keeps(&b.h, theirs, "image/png", png(2), "The day").await;
    turn.send_files(b.h.ctx(), &files(theirs, &[&of_theirs]))
        .await;
    for id in ["../../openalgo.db", "https://192.0.2.20/a.png"] {
        turn.send_files(b.h.ctx(), &files(mine, &[id])).await;
    }
    let sent = b.fake.of(&discord_says(DIRECT)).split_off(1);
    assert!(sent.iter().all(|a| a.body["content"] == NOT_SENT));
    assert_eq!(
        sent.len(),
        3,
        "nothing is said of a chat that is not theirs"
    );
}

/// What the description says is masked as the answer's text is.
#[tokio::test]
async fn a_description_leaves_without_a_key() {
    let b = discord(vec![]).await;
    let chat = chat_of(&b.h, "trader");
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let alt = format!("The day, with {}", key);
    let id = keeps(&b.h, chat, "image/png", png(1), &alt).await;
    let turn = turn(&b.h, ChannelName::Discord).await;
    turn.send_files(b.h.ctx(), &files(chat, &[&id])).await;
    let sent = b.fake.of(&discord_says(DIRECT)).pop().unwrap().body;
    let form = sent.as_str().unwrap();
    assert!(form.contains("The day, with") && form.contains("redacted"));
    assert!(!form.contains(&key));
}

/// How the right to an answer ends while it is on its way.
#[derive(Debug, Clone, Copy)]
enum Ends {
    Paused,
    Unpaired,
    SignedOut,
    Disconnected,
}

/// The web's `test_a_file_is_not_uploaded_once_the_pairing_ends_after_its_place_was_asked_for`,
/// the step after it, and every other way it ends.
#[tokio::test]
async fn slack_is_sent_no_step_of_a_file_once_the_pairing_ends() {
    let put = format!("POST {}", SLACK_PLACE);
    for end in [
        Ends::Paused,
        Ends::Unpaired,
        Ends::SignedOut,
        Ends::Disconnected,
    ] {
        for (held, asked) in [(PLACE_ASKED, [1, 0, 0]), (put.as_str(), [1, 1, 0])] {
            let b = slack(draws("Here is the day.")).await;
            acme(&b.h).await;
            let go_on = b.fake.holds(held);
            b.says_in_slack("Draw my day").await;
            b.fake.asked(held, 1).await;
            match end {
                Ends::Paused => b.switch("slack", json!({"enabled": false})).await,
                Ends::Unpaired => {
                    let paired = "/agent/api/channels/slack";
                    assert_eq!(b.h.json("DELETE", paired, None).await.0, StatusCode::OK);
                }
                Ends::SignedOut => b.signs_out().await,
                Ends::Disconnected => {
                    let app = one("slack");
                    assert_eq!(b.h.json("DELETE", &app, None).await.0, StatusCode::OK);
                }
            }
            go_on.notify_one();
            b.settled(ChannelName::Slack).await;
            b.a_moment().await;
            let count = |what: &str| b.fake.of(what).len();
            let done = [count(PLACE_ASKED), count(&put), count(SHARED)];
            assert_eq!(done, asked, "{:?}", end);
            assert_eq!(count(SLACK_SAYS), 2, "{:?}: the words and no line", end);
        }
    }
}

/// The same once its chat is deleted: the trader took it away.
#[tokio::test]
async fn a_file_is_shown_nowhere_once_its_chat_is_deleted() {
    let put = format!("POST {}", SLACK_PLACE);
    for (held, asked) in [(SLACK_SAYS, [0, 0]), (put.as_str(), [1, 0])] {
        let b = slack(draws("Here is the day.")).await;
        acme(&b.h).await;
        let go_on = b.fake.holds(held);
        let before = b.fake.of(held).len();
        b.says_in_slack("Draw my day").await;
        b.fake.asked(held, before + 1).await;
        deletes_the_chats(&b.h).await;
        go_on.notify_one();
        b.settled(ChannelName::Slack).await;
        b.a_moment().await;
        let count = |what: &str| b.fake.of(what).len();
        assert_eq!([count(&put), count(SHARED)], asked);
        assert_eq!(count(SLACK_SAYS), 2, "the words, and no line after them");
    }
}

/// The web's `test_whatsapp_sends_nothing_once_linked_again`, and a pause
/// while the bytes are on their way.
#[tokio::test]
async fn whatsapp_shows_no_file_once_the_pairing_ends() {
    let w = WhatsApp::on(draws("Here is the day.")).await;
    acme(&w.h).await;
    let go_on = w.phone.is_slow();
    w.says("Draw my day").await;
    w.phone.uploads(1).await;
    w.switch(json!({"enabled": false})).await;
    go_on.add_permits(1);
    w.settled().await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(w.phone.files().is_empty());
    assert_eq!(w.phone.sent(), ["Here is the day."]);

    w.switch(json!({"enabled": true})).await;
    let chat = chat_of(&w.h, "trader");
    let id = keeps(&w.h, chat, "image/png", png(2), "The day").await;
    let turn = turn(&w.h, ChannelName::WhatsApp).await;
    w.link("trader", "2026-10-02 10:00:00");
    turn.send_files(w.h.ctx(), &files(chat, &[&id])).await;
    assert!(w.phone.files().is_empty());
    assert_eq!(w.phone.sent().len(), 1);
}

/// A file Telegram refuses is not sent again as a document to somebody who is
/// not to have it any more, nor by a bot the trader stopped.
#[tokio::test]
async fn telegram_gets_no_document_once_the_pairing_or_the_bot_ends() {
    for stops_the_bot in [false, true] {
        let t = telegram(vec![]).await;
        let chat = chat_of(&t.h, "trader");
        let id = keeps(&t.h, chat, "image/png", png(1), "The day").await;
        let refuse = t.fake.refuses("sendPhoto");
        let turn = turn(&t.h, ChannelName::Telegram).await;
        let app = t.h.ctx().clone();
        let sending = tokio::spawn(async move {
            turn.send_files(&app, &files(chat, &[&id])).await;
        });
        t.fake.asked("sendPhoto", 1).await;
        match stops_the_bot {
            true => t.bot_runs(false),
            false => t.switch(json!({"enabled": false})).await,
        }
        refuse.notify_one();
        sending.await.unwrap();
        assert_eq!(t.fake.sent()[1..], ["sendPhoto"], "{}", stops_the_bot);
    }
}

/// A file an app asks to send later is asked for again after the pause.
#[tokio::test]
async fn no_file_of_a_chat_that_was_deleted_during_a_pause_is_sent() {
    let b = discord(vec![]).await;
    let chat = chat_of(&b.h, "trader");
    let id = keeps(&b.h, chat, "image/png", png(1), "The day").await;
    let there = discord_says(DIRECT);
    b.fake.pauses(&there, "1");
    let turn = turn(&b.h, ChannelName::Discord).await;
    let app = b.h.ctx().clone();
    let sending = tokio::spawn(async move {
        turn.send_files(&app, &files(chat, &[&id])).await;
    });
    b.fake.asked(&there, 2).await;
    deletes_the_chats(&b.h).await;
    sending.await.unwrap();
    assert_eq!(b.fake.of(&there).len(), 2);
}

/// A file is in memory as a whole, so there is one at a time.
#[tokio::test]
async fn one_file_is_on_its_way_at_a_time() {
    let w = WhatsApp::on(vec![]).await;
    let chat = chat_of(&w.h, "trader");
    let go_on = w.phone.is_slow();
    let mut sending = tokio::task::JoinSet::new();
    for n in 1..=3 {
        let id = keeps(&w.h, chat, "image/png", png(n), "The day").await;
        let (app, turn) = (w.h.ctx().clone(), turn(&w.h, ChannelName::WhatsApp).await);
        sending.spawn(async move { turn.send_files(&app, &files(chat, &[&id])).await });
    }
    w.phone.uploads(1).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(w.phone.uploading(), 1);
    go_on.add_permits(1);
    while let Some(sent) = sending.join_next().await {
        sent.unwrap();
    }
    assert_eq!(w.phone.files().len(), 3);
}
