//! How the chat gets a page, and the frame the page runs in (the web's
//! `blueprints/agent_apps.py`).
//!
//! The frame is a fixed page of ours that waits for the chat to post the
//! connector's page, writes it in its own place and is gone. It is sent with
//! the policy of that one page ([`Network::header`]), which holds over what
//! is written. The web sends one frame to everybody, with the widest policy
//! any page may have; here it is the page's own, behind the sign-in, so what
//! a page may reach is decided by the server alone.

use super::policy::{Network, Place};
use super::reach;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use axum::http::{header, HeaderName};
use serde_json::{json, Value};

/// The frame's page. It takes one message, from the chat that holds the
/// frame. `document.open` drops this listener with every other, so nothing of
/// it is left once the connector's page runs.
///
/// It first looks for a way to the app (`commands::frames`), in the very
/// window the connector's page would run in, and with one left it takes no
/// page. The proof in a real window was made on CI's computers; the web view
/// is the trader's own and changes with its updates.
pub const FRAME_PAGE: &str = r#"<!DOCTYPE html>
<meta charset="utf-8">
<script>
(() => {
  const ways = [
    "__TAURI_INTERNALS__",
    "ipc.postMessage",
    "chrome.webview",
    "webkit.messageHandlers.ipc.postMessage",
  ].filter((way) => way.split(".").reduce((from, name) => from?.[name], self) !== undefined);
  let written = ways.length > 0;
  addEventListener("message", (event) => {
    if (written || event.source !== parent) return;
    const data = event.data;
    if (!data || data.type !== "openalgo-view-page" || typeof data.html !== "string") return;
    written = true;
    document.open();
    document.write(data.html);
    document.close();
  });
  parent.postMessage({ type: "openalgo-view-frame", ways }, "*");
})();
</script>
"#;

/// What the frame's page may not use, whatever OpenAlgo's own pages may: no
/// microphone, camera, clipboard, screen or place, and nothing that asks the
/// trader for one.
const FRAME_PERMISSIONS: &str = "accelerometer=(), autoplay=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), display-capture=(), encrypted-media=(), fullscreen=(), gamepad=(), geolocation=(), gyroscope=(), hid=(), idle-detection=(), local-fonts=(), magnetometer=(), microphone=(), midi=(), payment=(), picture-in-picture=(), publickey-credentials-get=(), screen-wake-lock=(), serial=(), storage-access=(), usb=(), web-share=(), window-management=(), xr-spatial-tracking=()";

/// What the frame is sent with besides its policy. Its policy is what lets
/// OpenAlgo frame it; the older header says the same to a browser that reads
/// only that one.
pub static FRAME_HEADERS: [(HeaderName, &str); 6] = [
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
    (header::REFERRER_POLICY, "no-referrer"),
    (
        HeaderName::from_static("permissions-policy"),
        FRAME_PERMISSIONS,
    ),
    (
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    ),
    (header::CACHE_CONTROL, "private, no-store"),
];

/// A page of the trader's chat as the chat writes it into a frame, for
/// somebody who looks at it on this computer (`seen_here`) or elsewhere.
/// Blocking, as is [`frame`].
pub fn page(
    app: &AppState,
    user: &str,
    chat: i64,
    digest: &str,
    seen_here: bool,
) -> Result<Value, Refusal> {
    let (page, spec) = reach::shown(app, user, chat, digest)?;
    let place = Place::of(app, &spec.url, seen_here).map_err(reach::failed)?;
    let network = Network::of(&page, &place);
    Ok(json!({
        "server": page.server,
        "uri": page.uri,
        "html": page.html,
        "connect_domains": network.connect,
        "resource_domains": network.resources,
        "refused_domains": network.refused,
        "border": page.border,
        "loopback": place.is_here(),
    }))
}

/// The policy the frame of a page is sent with.
pub fn frame(
    app: &AppState,
    user: &str,
    chat: i64,
    digest: &str,
    seen_here: bool,
) -> Result<String, Refusal> {
    let (page, spec) = reach::shown(app, user, chat, digest)?;
    let place = Place::of(app, &spec.url, seen_here).map_err(reach::failed)?;
    Ok(Network::of(&page, &place).header())
}
