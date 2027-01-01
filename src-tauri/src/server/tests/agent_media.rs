//! The images, videos and sound of a chat over HTTP
//! (`GET /agent/api/media/{chat}/{id}`), the web's `TestServing`.

use super::*;
use crate::agent::conversations::store as chats;
use crate::agent::media::found::{by_name, Found, Source};

/// The bytes of a small GIF.
fn gif() -> Vec<u8> {
    [b"GIF89a".as_slice(), &[1; 90]].concat()
}

struct Kept {
    h: H,
    cookie: String,
    chat: i64,
    path: String,
}

/// A chat of `user` with one image in it, as its path and the chat's number.
async fn chat_of(h: &H, user: &str) -> (i64, String) {
    let app = h.ctx();
    let conn = app.sqlite.conn().unwrap();
    let chat = chats::create_conversation(&conn, user, None, "chat", app.now());
    let chat = chat.unwrap().id;
    drop(conn);
    let found = Found {
        media: by_name("image/gif").unwrap(),
        source: Source::Bytes(gif()),
    };
    let describe = |_| "A chart".to_string();
    let shown = app.agent.media().keep(app, chat, &[found], describe).await;
    let url = shown.items[0].to_json()["url"].clone();
    (chat, url.as_str().unwrap().to_string())
}

async fn kept() -> Kept {
    let h = H::new();
    h.setup();
    let (cookie, _) = h.session(true);
    let (chat, path) = chat_of(&h, USER).await;
    Kept {
        h,
        cookie,
        chat,
        path,
    }
}

type Answered = (StatusCode, axum::http::HeaderMap, Vec<u8>);

impl Kept {
    async fn get(&self, path: &str, range: Option<&str>) -> Answered {
        let mut asked = with_session(get(path), &self.cookie, None);
        if let Some(range) = range {
            asked
                .headers_mut()
                .insert(header::RANGE, range.parse().unwrap());
        }
        self.h.send(asked).await
    }
}

fn said(headers: &axum::http::HeaderMap, name: &str) -> String {
    let value = headers.get(name).map(|v| v.to_str().unwrap());
    value.unwrap_or_default().to_string()
}

#[tokio::test]
async fn the_owner_gets_the_file_and_it_can_only_be_media() {
    let k = kept().await;
    for path in [k.path.clone(), format!("{}?download=1", k.path)] {
        let (status, headers, body) = k.get(&path, None).await;
        assert_eq!((status, body), (StatusCode::OK, gif()));
        for (name, wanted) in [
            ("content-type", "image/gif"),
            ("content-length", "96"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", "default-src 'none'; sandbox"),
            ("cross-origin-resource-policy", "same-origin"),
            ("cache-control", "private, no-store"),
            ("accept-ranges", "bytes"),
        ] {
            assert_eq!(said(&headers, name), wanted, "{}", name);
        }
    }
    let (_, headers, _) = k.get(&k.path, None).await;
    assert!(headers.get(header::CONTENT_DISPOSITION).is_none());
    let (_, headers, _) = k.get(&format!("{}?download=1", k.path), None).await;
    let id: String = k.path.rsplit('/').next().unwrap().chars().take(8).collect();
    let name = format!("attachment; filename=\"openalgo-image-{}.gif\"", id);
    assert_eq!(said(&headers, "content-disposition"), name);
}

#[tokio::test]
async fn nobody_else_gets_it() {
    let k = kept().await;
    let (other, theirs) = chat_of(&k.h, "another").await;
    let id = theirs.rsplit('/').next().unwrap();
    for path in [
        theirs.clone(),
        format!("/agent/api/media/{}/{}", k.chat, id),
        k.path
            .replace(&format!("/{}/", k.chat), &format!("/{}/", other)),
        format!("/agent/api/media/{}/..%2F..%2Fopenalgo.db", k.chat),
        format!("/agent/api/media/{}/{}", k.chat, "A".repeat(22)),
    ] {
        let (status, _, body) = k.get(&path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{}", path);
        let told: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            told["message"], "That file is not in this chat.",
            "{}",
            path
        );
    }
    let (anonymous, _) = k.h.session(false);
    let asked = with_session(get(&k.path), &anonymous, None);
    let (status, _, body) = k.h.send(asked).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!body.starts_with(b"GIF"));
}

/// How a video seeks.
#[tokio::test]
async fn a_part_of_the_file_is_sent_when_it_is_asked_for() {
    let k = kept().await;
    for (range, sent, told) in [
        ("bytes=0-7", 0..8, "bytes 0-7/96"),
        ("bytes=90-", 90..96, "bytes 90-95/96"),
        ("bytes=-6", 90..96, "bytes 90-95/96"),
        ("bytes=90-4000", 90..96, "bytes 90-95/96"),
        ("bytes=-4000", 0..96, "bytes 0-95/96"),
    ] {
        let (status, headers, body) = k.get(&k.path, Some(range)).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT, "{}", range);
        assert_eq!(said(&headers, "content-range"), told, "{}", range);
        assert_eq!(said(&headers, "content-length"), sent.len().to_string());
        assert_eq!(body, gif()[sent], "{}", range);
    }
    for range in ["bytes=96-", "bytes=-0"] {
        let (status, headers, body) = k.get(&k.path, Some(range)).await;
        assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE, "{}", range);
        assert_eq!(said(&headers, "content-range"), "bytes */96");
        assert!(body.is_empty());
    }
    // Several parts, and what is no range, get the whole file.
    for range in ["bytes=0-1,4-5", "bytes=9-2", "lines=1-2", "bytes=a-b"] {
        let (status, _, body) = k.get(&k.path, Some(range)).await;
        assert_eq!((status, body), (StatusCode::OK, gif()), "{}", range);
    }
}

#[tokio::test]
async fn a_deleted_chat_leaves_nothing_to_load() {
    let k = kept().await;
    let (cookie, csrf) = k.h.session(true);
    let asked = Request::builder()
        .method(Method::DELETE)
        .uri(format!("/agent/api/conversations/{}", k.chat))
        .body(Body::empty())
        .unwrap();
    let (status, _) = k.h.json(with_session(asked, &cookie, Some(&csrf))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(k.get(&k.path, None).await.0, StatusCode::NOT_FOUND);
    let data = &k.h.ctx().data_dir;
    let folder = crate::agent::media::file::folder(data, k.chat);
    assert!(!folder.exists());
}
