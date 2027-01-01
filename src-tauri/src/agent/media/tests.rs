//! The web's `test_agent_inline_media.py` cases of finding, fetching and
//! keeping (openalgo#2709, openalgo#2733), and what the desktop adds: a limit
//! over every chat, the start's tidying, a stop and a reset. Nothing here
//! leaves the computer: a fetch goes to a server of the test's own, reached
//! through a widened [`Reach`], and the real one is shown refusing it.

use super::fetch::{download, Reach};
use super::file::{self, Part};
use super::found::{
    alt_text, by_name, in_answer, links_in_answer, Found, Kind, Source, MAX_LINKS_PER_ANSWER,
    MAX_PER_ANSWER,
};
use super::links::{Links, Offered, MAX_CHATS, MAX_PER_CHAT as MAX_LINKS};
use super::store::{self, MAX_BYTES, MAX_PER_CHAT};
use super::{limit, NotKept, Shown, Why};
use crate::agent::conversations::store as chats;
use crate::agent::outbound::fake::{Answer, FakeServer};
use crate::agent::outbound::place::Place;
use crate::agent::providers::egress::{Looking, Lookup, SystemLookup};
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use base64::Engine;
use serde_json::{json, Map, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const IMAGE: &str = "https://media.example/files/0ab5/C4Uw4mvV2SREl1EiIJfrx_xgrbUqpn.png";
const A_WHILE: Duration = Duration::from_secs(20);

fn png() -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n".as_slice(), &[0; 200]].concat()
}

/// A GIF and an MP4 as text, which the test's server sends.
fn gif() -> String {
    format!("GIF89a{}", "\0".repeat(200))
}

fn mp4() -> String {
    format!("\0\0\0\x18ftypmp42{}", "\0".repeat(200))
}

fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn none() -> Map<String, Value> {
    Map::new()
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn addresses(found: &[Found]) -> Vec<&str> {
    found.iter().filter_map(Found::address).collect()
}

fn text(text: &str) -> Value {
    json!([{"type": "text", "text": text}])
}

// ------------------------------------------------------- what an answer has

#[test]
fn what_an_answer_marks_as_media_is_found() {
    let marked = |item: Value| in_answer(Some(&json!([item])), &none());
    let block = marked(json!({"type": "image", "data": b64(&png()), "mimeType": "image/png"}));
    assert_eq!(block[0].media.mime, "image/png");
    assert!(block[0].source == Source::Bytes(png()));
    let clip = "https://cdn.example/a/clip";
    let link = marked(json!({"type": "resource_link", "uri": clip, "mimeType": "video/mp4"}));
    assert_eq!(
        (link[0].media.kind, link[0].address()),
        (Kind::Video, Some(clip))
    );
    let untyped = marked(json!({"type": "resource", "resource": {"uri": IMAGE}}));
    assert_eq!(
        (untyped[0].media.mime, untyped[0].address()),
        ("image/png", Some(IMAGE))
    );
    let blob = marked(json!({"type": "resource", "resource":
        {"uri": "x:/a", "blob": b64(mp4().as_bytes()), "mimeType": "video/mp4"}}));
    assert_eq!(blob[0].media.kind, Kind::Video);
    let sound = marked(json!({"type": "audio", "data": b64(b"ID3x"), "mimeType": "audio/mp3"}));
    assert_eq!(sound[0].media.mime, "audio/mpeg");
}

/// An address in the answer's text is one a connector named, not its output.
#[test]
fn an_address_in_the_text_is_named_and_not_marked() {
    let said = json!({"images": [{"url": IMAGE, "width": 1024}]}).to_string();
    let content = text(&said.replace('/', "\\/"));
    assert!(in_answer(Some(&content), &none()).is_empty());
    let named = links_in_answer(Some(&content), None, &none());
    assert_eq!(
        (addresses(&named), named[0].media.mime),
        (vec![IMAGE], "image/png")
    );

    let structured = json!({"data": {"video": {"url": "https://cdn.example/out/v.webm"}}});
    let inside = links_in_answer(None, Some(&structured), &none());
    assert_eq!(inside[0].media.mime, "video/webm");
    let resource = json!([{"type": "resource", "resource": {"uri": "x:/doc", "text": IMAGE}}]);
    assert!(in_answer(Some(&resource), &none()).is_empty());
    let named = links_in_answer(Some(&resource), None, &none());
    assert_eq!(addresses(&named), [IMAGE]);
}

/// A server may echo its arguments, and those are the model's words.
#[test]
fn an_address_the_call_sent_is_dropped_whatever_its_query() {
    let sent = "https://cdn.example/in/source.png";
    let arguments = object(json!({"image_url": sent}));
    let said = json!({"input": format!("{}?w=512", sent), "output": IMAGE}).to_string();
    let named = links_in_answer(Some(&text(&said)), None, &arguments);
    assert_eq!(addresses(&named), [IMAGE]);
    let linked = json!([{"type": "resource_link", "uri": format!("{}?w=2", sent),
                         "mimeType": "image/png"}]);
    assert!(in_answer(Some(&linked), &arguments).is_empty());
}

#[test]
fn what_openalgo_does_not_show_is_not_found() {
    for address in [
        "http://cdn.example/a.png",
        "https://user:pass@cdn.example/a.png",
        "https://cdn.example/a.svg",
        "https://cdn.example/a.html",
        "https://cdn.example/report",
    ] {
        assert!(links_in_answer(Some(&text(address)), None, &none()).is_empty());
        let linked = json!([{"type": "resource_link", "uri": address}]);
        assert!(in_answer(Some(&linked), &none()).is_empty(), "{}", address);
    }
    let content = json!([
        {"type": "image", "data": b64(b"<svg/>"), "mimeType": "image/svg+xml"},
        {"type": "image", "data": b64(mp4().as_bytes()), "mimeType": "video/mp4"},
        {"type": "resource_link", "uri": "https://cdn.example/a.png", "mimeType": "video/mp4"},
        {"type": "image", "data": "", "mimeType": "image/png"},
        {"type": "image", "data": "not base64!", "mimeType": "image/png"},
        "text",
    ]);
    assert!(in_answer(Some(&content), &none()).is_empty());
}

#[test]
fn an_answer_shows_eight_and_names_thirty_two_each_once() {
    let urls: Vec<String> = (0..40)
        .map(|n| format!("https://cdn.example/{}.png", n))
        .collect();
    let twice: Vec<&String> = [&urls[0]].into_iter().chain(&urls).collect();
    let linked: Vec<Value> = twice
        .iter()
        .map(|url| json!({"type": "resource_link", "uri": url}))
        .collect();
    let found = in_answer(Some(&json!(linked)), &none());
    assert_eq!(addresses(&found), urls[..MAX_PER_ANSWER]);
    let words: Vec<&str> = twice.iter().map(|url| url.as_str()).collect();
    let named = links_in_answer(Some(&text(&words.join(", "))), None, &none());
    assert_eq!(addresses(&named), urls[..MAX_LINKS_PER_ANSWER]);
}

#[test]
fn the_description_is_the_prompt_else_what_and_whose() {
    let alt = |arguments: Value, kind| alt_text(&object(arguments), kind, "Acme");
    let asked = json!({"input": {"prompt": " a  red\ncandle\u{202e} "}});
    assert_eq!(alt(asked, Kind::Image), "a red candle");
    assert_eq!(alt(json!({"query": "x"}), Kind::Video), "Video from Acme");
    assert_eq!(
        alt(json!({"prompt": "w".repeat(500)}), Kind::Image).len(),
        200
    );
}

// ---------------------------------------------------------------- fetching

struct Desk {
    t: TestCtx,
    http: FakeServer,
    chat: i64,
}

fn reach(http: &FakeServer) -> Reach {
    Reach {
        lookup: Arc::new(SystemLookup),
        scheme: "http",
        port: http.port,
        place: Place::ThisComputer,
    }
}

/// An app with one chat, and a media host on this computer.
async fn desk() -> Desk {
    let t = build(BrokerRegistry::new(), chrono::Utc::now());
    let http = FakeServer::start().await;
    http.script("/cat.gif", vec![Answer::text(200, "image/gif", gif())]);
    let clip = Answer::text(200, "video/mp4; codecs=avc1", mp4());
    http.script("/clip.mp4", vec![clip]);
    t.ctx.agent.media().reach_with(reach(&http));
    let chat = new_chat(&t);
    Desk { t, http, chat }
}

fn new_chat(t: &TestCtx) -> i64 {
    let conn = t.ctx.sqlite.conn().unwrap();
    let chat = chats::create_conversation(&conn, "trader", None, "chat", t.ctx.now());
    chat.unwrap().id
}

impl Desk {
    async fn fetch_by(
        &self,
        reach: &Reach,
        address: &str,
        mime: &str,
        limits: (u64, Duration),
    ) -> Result<&'static str, NotKept> {
        let data = &self.t.ctx.data_dir;
        let mut part = Part::create(data, self.chat, &file::new_id()).await?;
        let expected = by_name(mime).unwrap();
        let fetched = download(reach, address, expected, &mut part, limits).await;
        fetched.map(|media| media.mime)
    }

    async fn fetch(&self, path: &str, mime: &str) -> Result<&'static str, NotKept> {
        let (reach, address) = (reach(&self.http), self.http.url(path));
        self.fetch_by(&reach, &address, mime, (1024, A_WHILE)).await
    }

    async fn keep(&self, found: &[Found]) -> Shown {
        self.keep_in(self.chat, found).await
    }

    async fn keep_in(&self, chat: i64, found: &[Found]) -> Shown {
        let app = &self.t.ctx;
        let describe = |kind: Kind| format!("{} for a test", kind.as_str());
        app.agent.media().keep(app, chat, found, describe).await
    }

    fn at(&self, path: &str, mime: &str) -> Found {
        Found {
            media: by_name(mime).unwrap(),
            source: Source::Address(self.http.url(path)),
        }
    }

    fn files(&self, chat: i64) -> Vec<PathBuf> {
        let folder = file::folder(&self.t.ctx.data_dir, chat);
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.map(|e| e.unwrap().path()).collect()
    }

    fn rows(&self) -> i64 {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        conn.query_row("SELECT COUNT(*) FROM ag_media", [], |r| r.get(0))
            .unwrap()
    }

    fn sql(&self, sql: &str) {
        self.t.ctx.sqlite.conn().unwrap().execute(sql, []).unwrap();
    }
}

fn block(mime: &str, bytes: Vec<u8>) -> Found {
    Found {
        media: by_name(mime).unwrap(),
        source: Source::Bytes(bytes),
    }
}

/// An item as the chat is given it.
fn shown(shown: &Shown, at: usize) -> Value {
    shown.items[at].to_json()
}

#[tokio::test]
async fn a_fetch_sends_nothing_but_the_request() {
    let d = desk().await;
    assert_eq!(d.fetch("/cat.gif", "image/gif").await, Ok("image/gif"));
    let seen = &d.http.seen_at("/cat.gif")[0];
    let mut names: Vec<&str> = seen.headers.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["accept", "accept-encoding", "host", "user-agent"]);
    assert_eq!(seen.header("accept"), Some("image/*"));
    assert_eq!(seen.header("accept-encoding"), Some("identity"));
}

#[tokio::test]
async fn a_redirect_is_followed_when_each_step_is_allowed() {
    let d = desk().await;
    let to = |location: String| Answer::text(302, "text/plain", "").with("Location", location);
    d.http.script("/hop.gif", vec![to("/cat.gif".into())]);
    assert_eq!(d.fetch("/hop.gif", "image/gif").await, Ok("image/gif"));
    let before = d.http.seen().len();
    for (path, away) in [
        (
            "/private.gif",
            format!("http://169.254.169.254:{}/a.gif", d.http.port),
        ),
        ("/port.gif", "http://127.0.0.1:1/a.gif".to_string()),
        (
            "/login.gif",
            format!("http://x:y@127.0.0.1:{}/cat.gif", d.http.port),
        ),
        ("/file.gif", "file:///etc/hosts".to_string()),
    ] {
        d.http.script(path, vec![to(away)]);
        let refused = d.fetch(path, "image/gif").await.unwrap_err();
        assert!(
            matches!(refused, NotKept::Not(Why::Unreachable, _)),
            "{}",
            path
        );
    }
    assert_eq!(d.http.seen().len(), before + 4, "no step after the first");
    d.http.script("/round.gif", vec![to("/round.gif".into())]);
    let refused = d.fetch("/round.gif", "image/gif").await;
    assert_eq!(refused, Err(NotKept::unreachable("too many redirects")));
    assert_eq!(d.http.seen_at("/round.gif").len(), 4);
}

struct Fixed(Vec<&'static str>);

impl Lookup for Fixed {
    fn lookup(&self, _host: String) -> Looking {
        let address = |a: &&str| SocketAddr::new(a.parse().unwrap(), 0);
        let found: Vec<SocketAddr> = self.0.iter().map(address).collect();
        Box::pin(async move { Ok(found) })
    }
}

/// The reach a chat's media is fetched with.
#[tokio::test]
async fn only_the_public_internet_is_reached() {
    let d = desk().await;
    let public = Reach::internet(Arc::new(SystemLookup));
    for address in [
        d.http.url("/cat.gif").as_str(),
        "https://127.0.0.1/cat.gif",
        "https://localhost/cat.gif",
        "https://[::1]/cat.gif",
        "https://10.1.2.3/cat.gif",
        "https://169.254.169.254/cat.gif",
        "https://user:word@8.8.8.8/cat.gif",
        "https://8.8.8.8:8443/cat.gif",
        "ftp://8.8.8.8/cat.gif",
        "cat.gif",
    ] {
        let refused = d
            .fetch_by(&public, address, "image/gif", (1024, A_WHILE))
            .await;
        assert!(
            matches!(refused, Err(NotKept::Not(Why::Unreachable, _))),
            "{}",
            address
        );
    }
    assert!(d.http.seen().is_empty());
    // One address on the internet does not excuse another.
    for hidden in ["127.0.0.1", "192.168.1.4", "169.254.169.254"] {
        let mixed = Reach::internet(Arc::new(Fixed(vec!["1.1.1.1", hidden])));
        let at = "https://media.example/cat.gif";
        let refused = d.fetch_by(&mixed, at, "image/gif", (1024, A_WHILE)).await;
        let expected = NotKept::unreachable("a host that is not on the internet");
        assert_eq!(refused, Err(expected), "{}", hidden);
    }
}

#[tokio::test]
async fn what_is_not_what_it_says_is_not_kept() {
    let d = desk().await;
    let page = "<!doctype html><script>alert(1)</script>";
    for (path, answer, why) in [
        (
            "/page.gif",
            Answer::text(200, "text/html", page),
            Why::NotMedia,
        ),
        (
            "/lie.gif",
            Answer::text(200, "image/gif", page),
            Why::NotMedia,
        ),
        (
            "/short.gif",
            Answer::text(200, "image/gif", "GIF"),
            Why::NotMedia,
        ),
        (
            "/empty.gif",
            Answer::text(200, "image/gif", ""),
            Why::NotMedia,
        ),
        (
            "/svg.gif",
            Answer::text(200, "image/svg+xml", "<svg/>"),
            Why::NotMedia,
        ),
        (
            "/missing.gif",
            Answer::text(404, "image/gif", gif()),
            Why::Unreachable,
        ),
        ("/gone.gif", Answer::none(), Why::Unreachable),
    ] {
        d.http.script(path, vec![answer]);
        let refused = d.fetch(path, "image/gif").await.unwrap_err();
        assert!(
            matches!(refused, NotKept::Not(w, _) if w == why),
            "{} {:?}",
            path,
            refused
        );
    }
    // An image where a video was named.
    let refused = d.fetch("/cat.gif", "video/mp4").await.unwrap_err();
    assert!(matches!(refused, NotKept::Not(Why::NotMedia, _)));
    assert!(d.files(d.chat).is_empty(), "nothing half written stays");
}

/// The body is a real image, which would be kept: what refuses it is its
/// header, so the client has to leave the header and the body as they came.
#[tokio::test]
async fn a_compressed_answer_is_refused_and_never_decoded() {
    let d = desk().await;
    let encoded = |with: &'static str| {
        let image = Answer::text(200, "image/gif", gif());
        vec![image.with("Content-Encoding", with)]
    };
    for encoding in ["gzip", "deflate", "br", "zstd", "gzip, identity"] {
        d.http.script("/zipped.gif", encoded(encoding));
        let refused = d.fetch("/zipped.gif", "image/gif").await;
        let expected = NotKept::unreachable("the host sent it compressed");
        assert_eq!(refused, Err(expected), "{}", encoding);
    }
    assert!(d.files(d.chat).is_empty());
    d.http.script("/plain.gif", encoded("identity"));
    assert_eq!(d.fetch("/plain.gif", "image/gif").await, Ok("image/gif"));
}

#[tokio::test]
async fn a_body_over_the_limit_is_not_read_to_its_end() {
    let d = desk().await;
    let big = format!("{}{}", gif(), "\0".repeat(4096));
    d.http
        .script("/big.gif", vec![Answer::text(200, "image/gif", big)]);
    assert_eq!(
        d.fetch("/big.gif", "image/gif").await,
        Err(NotKept::TooLarge(1024))
    );
    // One that does not say how long it is, and never ends.
    let endless = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = endless.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = endless.accept().await.unwrap();
        let _ = sock.read(&mut [0; 4096]).await;
        let head = "HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nConnection: close\r\n\r\n";
        let _ = sock
            .write_all(format!("{}{}", head, gif()).as_bytes())
            .await;
        while sock.write_all(&[0; 512]).await.is_ok() {}
    });
    let reach = Reach {
        port,
        ..reach(&d.http)
    };
    let address = format!("http://127.0.0.1:{}/endless.gif", port);
    let refused = d
        .fetch_by(&reach, &address, "image/gif", (1024, A_WHILE))
        .await;
    assert_eq!(refused, Err(NotKept::TooLarge(1024)));
}

#[tokio::test]
async fn a_slow_host_is_given_up_on() {
    let d = desk().await;
    let slow = Answer::text(200, "image/gif", gif()).after(Duration::from_secs(30));
    d.http.script("/slow.gif", vec![slow]);
    let (reach, address) = (reach(&d.http), d.http.url("/slow.gif"));
    let limits = (1024, Duration::from_millis(200));
    let refused = d.fetch_by(&reach, &address, "image/gif", limits).await;
    assert_eq!(refused, Err(NotKept::unreachable("it took too long")));
}

// ----------------------------------------------------------------- keeping

#[tokio::test]
async fn an_item_is_kept_once_and_shown_again() {
    let d = desk().await;
    let found = [block("image/png", png()), d.at("/clip.mp4", "video/mp4")];
    let first = d.keep(&found).await;
    assert_eq!(d.keep(&found).await, first);
    assert_eq!(d.http.seen_at("/clip.mp4").len(), 1, "fetched one time");
    let item = shown(&first, 0);
    let id = item["id"].as_str().unwrap();
    assert!(file::is_id(id));
    assert_eq!(
        item,
        json!({"id": id, "kind": "image", "mime": "image/png", "alt": "image for a test",
               "state": "ready", "url": format!("/agent/api/media/{}/{}", d.chat, id),
               "bytes": png().len()})
    );
    let conn = d.t.ctx.sqlite.conn().unwrap();
    let kept = store::find(&conn, d.chat, id).unwrap().unwrap();
    let path = kept.path(&d.t.ctx.data_dir, d.chat);
    assert_eq!(std::fs::read(&path).unwrap(), png());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
    }
    // By its own chat and its exact id only.
    assert!(store::find(&conn, d.chat + 1, id).unwrap().is_none());
    for other in ["../../agent", &format!("{}.json", id), "short", ""] {
        assert!(
            store::find(&conn, d.chat, other).unwrap().is_none(),
            "{}",
            other
        );
    }
}

#[tokio::test]
async fn each_item_says_what_became_of_it() {
    let d = desk().await;
    d.http
        .script("/page.gif", vec![Answer::text(200, "text/html", "<p>")]);
    let most = limit(Kind::Image);
    let found = [
        block("image/png", vec![0; most as usize + 1]),
        block("image/png", b"<html>".to_vec()),
        d.at("/page.gif", "image/gif"),
        d.at("/missing.gif", "image/gif"),
        d.at("/cat.gif", "image/gif"),
    ];
    let kept = d.keep(&found).await;
    let large = shown(&kept, 0);
    assert_eq!(
        (&large["state"], &large["url"], &large["limit_bytes"]),
        (&json!("too_large"), &json!(""), &json!(most))
    );
    assert_eq!(shown(&kept, 1)["state"], "ready");
    assert_eq!(
        kept.refused,
        [Why::NotMedia, Why::NotMedia, Why::Unreachable]
    );
    assert_eq!((d.files(d.chat).len(), d.rows()), (1, 1));
}

#[tokio::test]
async fn a_chat_and_the_computer_keep_only_so_much() {
    let d = desk().await;
    let first = d.keep(&[d.at("/clip.mp4", "video/mp4")]).await;
    let other = new_chat(&d.t);
    let row = |id: &str, chat: i64, bytes: i64| {
        format!(
            "INSERT INTO ag_media (id, conversation_id, mime, bytes, alt, source, created_at)
             VALUES ('{}', {}, 'image/gif', {}, '', '{}', 'now')",
            id, chat, bytes, id
        )
    };
    for n in 1..MAX_PER_CHAT {
        d.sql(&row(&format!("{:022}", n), d.chat, 1));
    }
    let cat = [d.at("/cat.gif", "image/gif")];
    assert_eq!(d.keep(&cat).await.refused, [Why::ChatFull]);
    assert_eq!(d.keep(&[d.at("/clip.mp4", "video/mp4")]).await, first);
    assert_eq!(d.keep_in(other, &cat).await.items.len(), 1);

    let third = new_chat(&d.t);
    d.sql(&row("of-another-chat-entire", other, MAX_BYTES));
    assert_eq!(d.keep_in(third, &cat).await.refused, [Why::StoreFull]);
    assert_eq!(
        d.http.seen_at("/cat.gif").len(),
        1,
        "asked before it is fetched"
    );
}

/// The chat is deleted, or the answer stopped, while an item is on its way.
#[tokio::test]
async fn nothing_stays_of_an_item_nobody_waits_for() {
    let d = desk().await;
    let slow = |path: &str, ms| {
        let answer = Answer::text(200, "image/gif", gif()).after(Duration::from_millis(ms));
        d.http.script(path, vec![answer]);
        [d.at(path, "image/gif")]
    };
    let asked = |path: &'static str| {
        let http = &d.http;
        async move {
            while http.seen_at(path).is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    };
    let found = slow("/stopped.gif", 20_000);
    {
        let keep = d.keep(&found);
        tokio::pin!(keep);
        tokio::select! {
            _ = &mut keep => panic!("it is slow"),
            _ = asked("/stopped.gif") => {}
        }
        assert_eq!(d.files(d.chat).len(), 1, "half written");
    }
    assert!(d.files(d.chat).is_empty());

    let found = slow("/deleted.gif", 400);
    let delete = async {
        asked("/deleted.gif").await;
        let gone = crate::agent::conversations::delete(&d.t.ctx, "trader", d.chat).await;
        assert!(gone.is_ok());
    };
    let (kept, ()) = tokio::join!(d.keep(&found), delete);
    assert!(kept.items.is_empty() && kept.refused == [Why::Unreachable]);
    assert!(d.files(d.chat).is_empty() && d.rows() == 0);
}

#[tokio::test]
async fn a_deleted_chat_takes_its_media_with_it_and_no_other() {
    let d = desk().await;
    let (app, other) = (&d.t.ctx, new_chat(&d.t));
    d.keep(&[block("image/png", png())]).await;
    d.keep_in(other, &[block("image/png", png())]).await;
    let links = app.agent.media().links();
    let now = Instant::now();
    for chat in [d.chat, other] {
        links.record(links.generation(), chat, vec![offered(IMAGE, "x")], now);
    }
    crate::agent::conversations::delete(app, "trader", d.chat)
        .await
        .unwrap();
    assert!(!file::folder(&app.data_dir, d.chat).exists());
    assert!(links.find(d.chat, IMAGE, now).is_none());
    assert_eq!((d.files(other).len(), d.rows()), (1, 1));
    assert!(links.find(other, IMAGE, now).is_some());
}

#[tokio::test]
async fn an_account_reset_removes_every_chats_media() {
    let d = desk().await;
    d.keep(&[block("image/png", png())]).await;
    crate::services::auth_service::AuthService::reset_account(&d.t.ctx).unwrap();
    assert!(!file::root(&d.t.ctx.data_dir).exists());
    assert_eq!(d.rows(), 0);
}

/// What a quit or a power cut left behind, and nothing newer than the start.
#[tokio::test]
async fn a_start_removes_what_no_chat_names() {
    let d = desk().await;
    let kept = d
        .keep(&[block("image/png", png()), d.at("/cat.gif", "image/gif")])
        .await;
    let app = &d.t.ctx;
    let folder = file::folder(&app.data_dir, d.chat);
    let (left, other) = (folder.join("half.part"), file::folder(&app.data_dir, 999));
    std::fs::write(&left, "x").unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("whole.png"), "x").unwrap();
    let id = shown(&kept, 0)["id"].as_str().unwrap().to_string();
    std::fs::remove_file(folder.join(format!("{}.png", id))).unwrap();

    store::sweep(app, SystemTime::now() - Duration::from_secs(3600)).unwrap();
    assert!(
        left.exists() && other.join("whole.png").exists(),
        "newer than the start"
    );
    store::sweep(app, SystemTime::now() + Duration::from_secs(5)).unwrap();
    assert!(!left.exists() && !other.exists());
    assert_eq!(
        (d.files(d.chat).len(), d.rows()),
        (1, 1),
        "the one that is whole"
    );
    // The lost one is fetched or written again.
    let again = d.keep(&[block("image/png", png())]).await;
    assert_ne!(shown(&again, 0)["id"], json!(id));
    assert_eq!(d.rows(), 2);
}

/// The start's tidying runs beside the first answers: it takes no folder that
/// a file is about to be written in.
#[tokio::test]
async fn a_start_leaves_the_folder_a_file_is_being_written_in() {
    let d = desk().await;
    let data = d.t.ctx.data_dir.clone();
    let folder = file::folder(&data, d.chat);
    let done = Arc::new(AtomicBool::new(false));
    let tidying = std::thread::spawn({
        let done = done.clone();
        move || {
            while !done.load(Ordering::Relaxed) {
                file::remove_empty(&folder);
            }
        }
    });
    let mut refused = 0;
    for _ in 0..500 {
        let part = Part::create(&data, d.chat, &file::new_id()).await;
        refused += usize::from(part.is_err());
    }
    done.store(true, Ordering::Relaxed);
    tidying.join().unwrap();
    assert_eq!(refused, 0);
}

// --------------------------------------------- the addresses to choose from

fn offered(address: &str, alt: &str) -> Offered {
    Offered {
        found: Found {
            media: by_name("image/png").unwrap(),
            source: Source::Address(address.to_string()),
        },
        alt: alt.to_string(),
    }
}

#[test]
fn only_the_exact_address_of_its_own_chat_is_found() {
    let (links, now) = (Links::default(), Instant::now());
    links.record(0, 21, vec![offered(IMAGE, "Top gainers")], now);
    assert_eq!(links.find(21, IMAGE, now).unwrap().alt, "Top gainers");
    for other in [
        format!("{}?x=1", IMAGE),
        IMAGE.to_uppercase(),
        IMAGE.replace("https", "http"),
        format!(" {}", IMAGE),
    ] {
        assert!(links.find(21, &other, now).is_none(), "{}", other);
    }
    assert!(links.find(22, IMAGE, now).is_none());
}

#[test]
fn a_chat_keeps_its_newest_addresses() {
    let (links, now) = (Links::default(), Instant::now());
    let url = |n: usize| format!("https://cdn.example/{}.png", n);
    for n in 0..MAX_LINKS + 3 {
        links.record(0, 23, vec![offered(&url(n), "x")], now);
    }
    links.record(0, 23, vec![offered(&url(5), "again")], now);
    let has = |n: usize| links.find(23, &url(n), now);
    assert!(has(0).is_none() && has(2).is_none());
    assert!(has(3).is_some() && has(MAX_LINKS + 2).is_some());
    assert_eq!(has(5).unwrap().alt, "again");
}

/// At most so many chats, a day, and nothing after a sign-out.
#[test]
fn the_record_of_addresses_is_bounded_and_ends_with_the_sign_in() {
    let (links, now) = (Links::default(), Instant::now());
    let after = |seconds| now + Duration::from_secs(seconds);
    for n in 0..=MAX_CHATS {
        links.record(0, n as i64, vec![offered(IMAGE, "x")], after(n as u64));
    }
    let late = after(MAX_CHATS as u64);
    assert!(links.find(0, IMAGE, late).is_none(), "the oldest went");
    assert!(links.find(1, IMAGE, late).is_some());
    assert!(links.find(1, IMAGE, after(24 * 3600 + 1)).is_none());

    let began = links.generation();
    links.clear();
    links.record(began, 7, vec![offered(IMAGE, "x")], late);
    assert!(links.find(1, IMAGE, late).is_none());
    assert!(
        links.find(7, IMAGE, late).is_none(),
        "an answer from before it"
    );
    links.record(links.generation(), 7, vec![offered(IMAGE, "x")], late);
    assert!(links.find(7, IMAGE, late).is_some());
}
