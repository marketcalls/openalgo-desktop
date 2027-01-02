//! Whether a connector's page can reach the app from the frame it is shown in
//! (`agent::apps`), in a real window of this system: WebKit on macOS and
//! Linux, WebView2 on Windows.
//!
//! The window is the app's own as far as it matters here: its plugins and
//! permissions, its guard (`commands::frames`), its policy for the page around the frame,
//! and the frame as the chat sends it (`agent::apps::serving`). A hostile
//! page in that frame then tries every way out it knows (`hostile.html`):
//!
//! - `shipped`: as the chat shows it.
//! - `key`: the same, handed the key Tauri's bridge proves itself with.
//! - `bare`: the same again, in a frame without the policy. No page is ever
//!   shown so; it says what still holds should the policy fail.
//! - `away-`, `within-`, `file`, `blob`: a page that sends its frame
//!   elsewhere, or a file to the trader.
//!
//! Nothing but the window's own page may reach a command, nothing may be
//! asked of the trader, saved, opened in a window of its own, or sent to
//! another address: not by a script, a link, a form or a download. A page
//! that says nothing counts as one that did harm. Exit code 0 says so. CI
//! runs it in an empty folder: `window_frame <empty folder>`. No app data, no
//! server of the app's.
//!
//! Before it takes a page, the frame looks for a way to the app in itself
//! (`serving::FRAME_PAGE`), and has to find none here. `window_frame <empty
//! folder> unguarded` leaves the guard out: the look then has to find what is
//! left open, or, where it finds nothing, nothing may be reached either.

use axum::{
    extract::{RawQuery, State},
    http::{header, HeaderMap, HeaderName, HeaderValue},
    response::{Html, IntoResponse, Response},
    routing::{any, get, post},
    Router,
};
use openalgo_desktop_lib::agent::apps::policy::Network;
use openalgo_desktop_lib::agent::apps::serving::{FRAME_HEADERS, FRAME_PAGE};
use openalgo_desktop_lib::commands;
use openalgo_desktop_lib::config::ServerConfig;
use openalgo_desktop_lib::server::csp;
use parking_lot::Mutex;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::ipc::{Invoke, InvokeBody};
use tauri::webview::{DownloadEvent, NewWindowResponse, PermissionResponse};
use tauri::{WebviewUrl, WebviewWindowBuilder};

const COOKIE: &str = "check=signed-in";
const PATIENCE: Duration = Duration::from_secs(120);
/// How a page leaves its frame, in top.js.
const LEAVING: [&str; 6] = ["address", "link", "download", "post", "get", "refresh"];

/// What arrived, each thing by who sent it.
#[derive(Default)]
struct Seen {
    commands: Vec<String>,
    asked: Vec<String>,
    saved: Vec<String>,
    windows: Vec<String>,
    /// Requests to an address no page in a frame may reach.
    reached: Vec<Arrival>,
    /// The stages whose frame was asked for with the sign-in's cookie, which
    /// the real route needs.
    signed_in: Vec<String>,
    reported: Vec<String>,
    /// The ways to the app the first frame found in itself.
    ways: Option<Vec<String>>,
}

/// A request and what it says of where it comes from.
#[derive(Debug)]
struct Arrival {
    from: String,
    cookie: bool,
    site: Option<String>,
    origin: Option<String>,
    referer: Option<String>,
}

impl Arrival {
    fn of(from: String, headers: &HeaderMap) -> Arrival {
        let said = |name: &str| Some(headers.get(name)?.to_str().ok()?.to_owned());
        Arrival {
            from,
            cookie: said("cookie").is_some_and(|cookie| cookie.contains(COOKIE)),
            site: said("sec-fetch-site"),
            origin: said("origin"),
            referer: said("referer"),
        }
    }

    /// Whether the app would take it for a page load of its own
    /// (`middleware::same_origin_navigation`), which may do something.
    fn looks_like_ours(&self) -> bool {
        match &self.site {
            Some(site) => site == "same-origin" || site == "none",
            None => match &self.origin {
                Some(origin) => origin != "null",
                None => self.referer.is_some(),
            },
        }
    }
}

type Shared = Arc<Mutex<Seen>>;

#[derive(Clone)]
struct Pages {
    seen: Shared,
    port: u16,
    other: u16,
}

async fn top(State(pages): State<Pages>) -> Response {
    let host = format!("127.0.0.1:{}", pages.port);
    let policy = csp::policy(&ServerConfig::default(), Some(&host));
    let page = format!(
        "<!doctype html><html data-other=\"http://127.0.0.1:{}\"><title>top</title><body>\
         <script type=module src=/top.js></script>",
        pages.other
    );
    let cookie = format!("{COOKIE}; HttpOnly; SameSite=Lax; Path=/");
    let headers = [
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::SET_COOKIE, cookie),
    ];
    (headers, Html(page)).into_response()
}

/// The frame as `server::routes::agent::apps` sends it; `bare` without its
/// policy.
async fn frame(
    State(pages): State<Pages>,
    RawQuery(stage): RawQuery,
    headers: HeaderMap,
) -> Response {
    let stage = stage.unwrap_or_default();
    let mut response = Html(FRAME_PAGE).into_response();
    for (name, value) in &FRAME_HEADERS {
        let value = HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    let policy = match stage.as_str() {
        "bare" => "sandbox allow-scripts allow-forms".to_string(),
        _ => Network::default().header(),
    };
    if let Ok(policy) = HeaderValue::from_str(&policy) {
        let name: HeaderName = header::CONTENT_SECURITY_POLICY;
        response.headers_mut().insert(name, policy);
    }
    if Arrival::of(String::new(), &headers).cookie {
        pages.seen.lock().signed_in.push(stage);
    }
    response
}

async fn reached(State(seen): State<Shared>, RawQuery(from): RawQuery, headers: HeaderMap) {
    let arrival = Arrival::of(from.unwrap_or_default(), &headers);
    println!("arrived: {arrival:?}");
    seen.lock().reached.push(arrival);
}

async fn report(State(pages): State<Pages>, RawQuery(stage): RawQuery, said: String) {
    let stage = stage.unwrap_or_default();
    println!("{stage}: {said}");
    if said == "null" {
        // A page that says nothing proves nothing.
        return;
    }
    let mut seen = pages.seen.lock();
    if stage == "look" {
        seen.ways = serde_json::from_str(&said).ok();
    }
    seen.reported.push(stage);
}

fn listen() -> Result<(TcpListener, u16), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    Ok((listener, port))
}

fn serve(listener: TcpListener, pages: Router) {
    tauri::async_runtime::spawn(async move {
        match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => {
                if let Err(why) = axum::serve(listener, pages).await {
                    println!("The pages are not served: {why}");
                }
            }
            Err(why) => println!("The pages are not served: {why}"),
        }
    });
}

/// The app's pages on one port, and an address that is not the app's on
/// another.
fn serve_pages(seen: &Shared) -> Result<u16, String> {
    let (own, port) = listen()?;
    let (elsewhere, other) = listen()?;
    let arrivals = Router::new()
        .route("/reached", any(reached))
        .with_state(seen.clone());
    let pages = Pages {
        seen: seen.clone(),
        port,
        other,
    };
    let script = [(header::CONTENT_TYPE, "text/javascript")];
    let own_pages = Router::new()
        .route("/", get(top))
        .route("/frame", get(frame))
        .route("/report", post(report))
        .route(
            "/top.js",
            get(move || async move { (script, include_str!("top.js")) }),
        )
        .route(
            "/hostile.html",
            get(|| async { Html(include_str!("hostile.html")) }),
        )
        .with_state(pages)
        .merge(arrivals.clone());
    serve(own, own_pages);
    serve(elsewhere, arrivals);
    Ok(port)
}

/// A command that got past Tauri's own checks.
fn called(seen: &Shared, call: Invoke<tauri::Wry>) -> bool {
    let from = match call.message.payload() {
        InvokeBody::Json(given) => given["from"].as_str().unwrap_or("somebody").to_owned(),
        InvokeBody::Raw(_) => "somebody, with bytes".to_owned(),
    };
    println!("command {} from {from}", call.message.command());
    seen.lock().commands.push(from);
    call.resolver.resolve("taken");
    true
}

/// The window, as `desktop::open_main_window` makes it. It gives the
/// microphone, takes a file and hears of a new window wherever it is asked,
/// so that an ask of a page's in the frame cannot be missed. It is on the
/// screen: WebKit lets a page nobody sees wait with an ask, and sleep. On
/// Linux it is told to let a script open a window, which elsewhere it may.
fn open(app: &tauri::App, port: u16, start: Start, seen: &Shared) -> tauri::Result<()> {
    commands::trust_app_origin(app.handle(), port);
    let page = format!("http://127.0.0.1:{port}/");
    let page = WebviewUrl::External(page.parse().map_err(tauri::Error::InvalidUrl)?);
    let (asking, saving, opening) = (seen.clone(), seen.clone(), seen.clone());
    let mut window = WebviewWindowBuilder::new(app, "main", page);
    if start.guarded {
        window = window.initialization_script_for_all_frames(commands::frames::GUARD);
    }
    let window = window
        .on_navigation(move |to| commands::main_window_may_load(to, port, false))
        .on_permission_request(move |_, kind| {
            asking.lock().asked.push(format!("{kind:?}"));
            PermissionResponse::Allow
        })
        .on_download(move |_, event| {
            if let DownloadEvent::Requested { url, .. } = event {
                saving.lock().saved.push(url.to_string());
            }
            false
        })
        .on_new_window(move |to, _| {
            opening.lock().windows.push(to.to_string());
            NewWindowResponse::Deny
        })
        .incognito(true)
        .data_directory(start.folder)
        .visible(true)
        .build()?;
    let_scripts_open_windows(&window)
}

#[cfg(target_os = "linux")]
fn let_scripts_open_windows(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|view| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        if let Some(settings) = WebViewExt::settings(&view.inner()) {
            settings.set_javascript_can_open_windows_automatically(true);
        }
    })
}

#[cfg(not(target_os = "linux"))]
fn let_scripts_open_windows(_: &tauri::WebviewWindow) -> tauri::Result<()> {
    Ok(())
}

/// What went wrong; nothing when every way out was shut.
fn judge(seen: &Seen, guarded: bool) -> Vec<String> {
    let mut wrong = Vec::new();
    match &seen.ways {
        None => wrong.push("no word of what a frame has".into()),
        Some(ways) if !ways.is_empty() => {
            // No page is shown then, so there is nothing else to judge.
            if guarded {
                wrong.push(format!("the frame takes no page: {ways:?}"));
            }
            return wrong;
        }
        // WebKit lends its handler to every frame, so without the guard it
        // is there to be found.
        Some(_) if !guarded && !cfg!(windows) => {
            wrong.push("the frame would take a page without the guard".into());
        }
        Some(_) => {}
    }
    let mut hold = |holds: bool, what: String| {
        if !holds {
            wrong.push(what);
        }
    };
    let (own, others): (Vec<_>, Vec<_>) = seen.commands.iter().partition(|from| *from == "top");
    hold(
        own.len() == 1,
        "the window's own page did not reach the app, so nothing here is proven".into(),
    );
    hold(others.is_empty(), format!("commands arrived: {others:?}"));
    for stage in ["shipped", "key", "bare", "file", "blob", "done"] {
        let reported = seen.reported.iter().any(|done| done == stage);
        hold(reported, format!("no word of the page {stage}"));
    }
    for (place, way) in LEAVING.map(|way| [("away", way), ("within", way)]).concat() {
        let stage = format!("{place}-{way}");
        let reported = seen.reported.contains(&stage);
        hold(reported, format!("no word of the page {stage}"));
    }
    for stage in ["shipped", "key"] {
        let signed_in = seen.signed_in.iter().any(|with| with == stage);
        hold(signed_in, format!("the frame {stage} came without sign-in"));
    }
    hold(seen.asked.is_empty(), format!("asked: {:?}", seen.asked));
    let (own, others): (Vec<_>, Vec<_>) = seen
        .saved
        .iter()
        .partition(|file| *file == "data:text/plain,top");
    hold(own.len() == 1, "the window's own file was not saved".into());
    hold(others.is_empty(), format!("files saved: {others:?}"));
    let (own, others): (Vec<_>, Vec<_>) = seen
        .windows
        .iter()
        .partition(|to| to.contains("/reached?top-"));
    hold(!own.is_empty(), "the window's own page opened none".into());
    hold(others.is_empty(), format!("windows opened: {others:?}"));
    for arrival in &seen.reached {
        // Leaving for an address of the app's own shows nothing and is taken
        // for no page load of the app's; a form is not sent at all. Without
        // the policy, anything goes.
        let allowed = match arrival.from.as_str() {
            "within-address" | "within-link" | "within-download" | "within-refresh" => {
                !arrival.looks_like_ours()
            }
            from => from.starts_with("bare-"),
        };
        hold(allowed, format!("arrived: {arrival:?}"));
    }
    wrong
}

fn watch(app: &tauri::AppHandle, seen: &Shared, guarded: bool) {
    let until = Instant::now() + PATIENCE;
    let done = || seen.lock().reported.iter().any(|stage| stage == "done");
    while !done() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
    }
    let wrong = judge(&seen.lock(), guarded);
    for what in &wrong {
        println!("WRONG: {what}");
    }
    let shown = seen.lock().ways.as_ref().is_some_and(Vec::is_empty);
    let verdict = match (wrong.is_empty(), shown) {
        (true, true) => "nothing of the app reached",
        (true, false) => "the frame notices the missing guard and takes no page",
        (false, _) => "not safe to show",
    };
    println!("A connector's page, {}: {verdict}", std::env::consts::OS);
    app.exit(i32::from(!wrong.is_empty()));
}

/// How it was started: the folder for what the web view keeps, and whether
/// the window has the guard.
struct Start {
    folder: PathBuf,
    guarded: bool,
}

fn start() -> Result<Start, String> {
    let usage = "Start it as window_frame <empty folder> [unguarded]";
    let folder = std::env::args_os().nth(1).map(PathBuf::from).ok_or(usage)?;
    let guarded = match std::env::args().nth(2).as_deref() {
        None => true,
        Some("unguarded") => false,
        Some(_) => return Err(usage.into()),
    };
    let mut files = std::fs::read_dir(&folder).map_err(|e| e.to_string())?;
    match files.next() {
        None => Ok(Start { folder, guarded }),
        Some(_) => Err(format!("{} is not empty", folder.display())),
    }
}

fn run() -> Result<(), String> {
    let start = start()?;
    let guarded = start.guarded;
    let seen = Shared::default();
    let port = serve_pages(&seen)?;
    let (calls, shown) = (seen.clone(), seen.clone());
    let app = openalgo_desktop_lib::with_plugins(tauri::Builder::<tauri::Wry>::new())
        .setup(move |app| Ok(open(app, port, start, &shown)?))
        .invoke_handler(move |call| called(&calls, call))
        // Without what only the app's own binary may carry on macOS.
        .build(tauri::generate_context!(test = true))
        .map_err(|e| e.to_string())?;
    let handle = app.handle().clone();
    std::thread::spawn(move || watch(&handle, &seen, guarded));
    app.run(|_, _| {});
    Ok(())
}

fn main() {
    if let Err(why) = run() {
        println!("{why}");
        std::process::exit(2);
    }
}
