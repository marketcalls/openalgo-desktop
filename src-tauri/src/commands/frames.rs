//! A page inside a page of the app window (a connector's page in the chat,
//! `agent::apps`) gets nothing of the window's bridge to the app.
//!
//! Tauri gives its bridge to the window's own page. What is left in a frame
//! differs by system: WebKit lends every frame the handler the bridge sends
//! through, and WebView2 runs every start script, the bridge's own with its
//! key among them, in every frame.
//!
//! `examples/window_frame` puts a hostile page in the frame, in a real window
//! of each system, and holds that no command of it reaches the app. That is
//! no promise for the trader's web view: the bridge cannot be taken away once
//! it is there, and WebView2 was seen to run the guard before it in the frame
//! of such a page and after it in a frame of our own origin. So the frame
//! looks for itself before it takes a page
//! (`agent::apps::serving::FRAME_PAGE`), and where a way to the app is left
//! no such page is shown.

/// Runs before any script of a frame that shows a page of OpenAlgo's, or one
/// with no address, and takes the ways to the app away. A frame on a broker's
/// sign-in page is none of OpenAlgo's and stays as it is.
///
/// WebKit lets no script take `webkit` itself away (the real window on Linux
/// showed it), so its handler loses what sends, and the way to it, at the
/// prototypes that carry them.
pub const GUARD: &str = r#"(() => {
  if (window === window.top) return;
  const ours = /^(about|blob|data):$/.test(location.protocol)
    || /^(127\.0\.0\.1|localhost)$/.test(location.hostname);
  if (!ours) return;
  const take = (from, name) => {
    try {
      Object.defineProperty(from, name, { value: undefined, configurable: false, writable: false });
    } catch {
      // Not there to take, or not ours to change.
    }
  };
  if (window.chrome) take(window.chrome, "webview");
  const kit = window.webkit;
  const handler = kit?.messageHandlers?.ipc;
  if (handler) take(Object.getPrototypeOf(handler), "postMessage");
  if (kit) take(Object.getPrototypeOf(kit), "messageHandlers");
  for (const name of ["webkit", "ipc", "__TAURI_INTERNALS__"]) take(window, name);
})();"#;
