//! What `/device` answers through the built-in tunnel (design 12): the
//! approval needs the trader's signed-in session, which stays on this
//! computer, so a phone that opens the tunnel's address is told where to
//! approve instead. A fixed page: no script, nothing of the request in it.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

/// The start-up page's own styles: the app's colours and card, light or dark
/// as the phone is (`src/lib/startupPage.test.ts` holds them to the app's).
const STYLE: &str = include_str!("../../../../bootstrap/startup.css");

const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

/// The page, naming this computer's address on the app's live `port`.
pub(crate) fn page(port: u16) -> Response {
    let html = format!(
        concat!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Approve on your computer - ",
            crate::product_name!(),
            "</title>\
         <style>{style}</style></head><body>\
         <main class=\"card\"><h1>Approve on your computer</h1>\
         <p>Approve this sign-in on the computer where ",
            crate::product_name!(),
            " runs. There, open \
         http://127.0.0.1:{port}/device, sign in if asked, and type the code your phone shows.</p>\
         </main></body></html>"
        ),
        style = STYLE,
        port = port
    );
    let mut resp = (StatusCode::OK, html).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn names_this_computers_address_in_the_apps_look() {
        let resp = page(5012);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_SECURITY_POLICY], CSP);
        let body = axum::body::to_bytes(resp.into_body(), 64 * 1024)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains("open http://127.0.0.1:5012/device, sign in"));
        assert!(html.contains("<main class=\"card\">"));
        assert!(html.contains("background: var(--surface);"));
        assert!(html.contains("prefers-color-scheme: dark"));
        assert!(!html.contains("<script"));
    }
}
