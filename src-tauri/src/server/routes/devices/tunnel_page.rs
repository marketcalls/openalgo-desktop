//! What `/device` answers through the built-in tunnel (design 12): the
//! approval needs the trader's signed-in session, which stays on this
//! computer, so a phone that opens the tunnel's address is told where to
//! approve instead. A fixed page: no script, nothing of the request in it.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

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
         <style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:3rem auto;\
         padding:0 1rem;line-height:1.5}}</style></head><body>\
         <h1>Approve on your computer</h1>\
         <p>Approve this sign-in on the computer where ",
            crate::product_name!(),
            " runs. There, open \
         http://127.0.0.1:{}/device, sign in if asked, and type the code your phone shows.</p>\
         </body></html>"
        ),
        port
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
