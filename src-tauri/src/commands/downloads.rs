//! The files the app window's pages save: exports, charts, watchlists,
//! workspaces.
//!
//! The pages save as they do in a browser, through a download link. WebView2
//! and WebKitGTK take it by themselves. On macOS the web view asks the app,
//! and wry cancels the download of a window that has no handler
//! (`wkwebview/navigation.rs`), so up to 1.0.16 nothing was saved there while
//! the page said "Downloaded". With [`handler`] the file goes to the
//! Downloads folder under the page's name; one already there is kept, and the
//! new one is numbered.

use super::app_page;
use tauri::webview::DownloadEvent;
use tauri::{Manager, Runtime, Url, Webview};

/// What the trader is told when a file did not reach the folder: macOS asks
/// once whether the app may use Downloads, and a no is kept.
const NOT_SAVED: &str = "The file could not be saved to your Downloads folder. Check that the disk has room. Then open System Settings, Privacy & Security, Files and Folders, allow OpenAlgo Desktop to use the Downloads folder, and save the file again.";

/// Whether the main window may save what is at `from`, while the server is
/// bound to `live` (0: not bound): what an app page made itself, or a file of
/// the app's own server. A broker's sign-in page opens in this window too
/// and saves nothing. A chart is saved from its picture's own address, which
/// names no page, so that one kind of it is let through.
pub fn may_save(from: &Url, live: u16, development: bool) -> bool {
    match from.scheme() {
        "blob" => Url::parse(from.path()).is_ok_and(|page| app_page(&page, live, development)),
        "data" => from.path().starts_with("image/png;"),
        _ => app_page(from, live, development),
    }
}

/// The main window's download handler. `live` answers the server's port.
pub fn handler<R: Runtime>(
    live: impl Fn() -> u16 + Send + Sync + 'static,
    not_saved: impl Fn(&Webview<R>) + Send + Sync + 'static,
) -> impl Fn(Webview<R>, DownloadEvent<'_>) -> bool + Send + Sync + 'static {
    let own = move |from: &Url| may_save(from, live(), cfg!(debug_assertions));
    move |view, event| match event {
        DownloadEvent::Requested { url, .. } => {
            let ok = own(&url);
            if !ok {
                tracing::warn!("Kept the OpenAlgo window from saving a file of another page");
            }
            ok
        }
        // A file refused above ends here too: macOS reports it as failed.
        DownloadEvent::Finished {
            url,
            success: false,
            ..
        } if own(&url) => {
            tracing::warn!("A file could not be saved to the Downloads folder");
            not_saved(&view);
            true
        }
        _ => true,
    }
}

/// Tell the trader that the file is not there: the page cannot know, and has
/// said that it is.
pub fn say_not_saved<R: Runtime>(view: &Webview<R>) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    view.app_handle()
        .dialog()
        .message(NOT_SAVED)
        .title("File not saved")
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_pages_save_a_file() {
        let may = |from: &str, live: u16| may_save(&Url::parse(from).unwrap(), live, false);
        for own in [
            "blob:http://127.0.0.1:5000/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
            "blob:http://localhost:5000/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
            "http://127.0.0.1:5000/logs/export?start_date=2026-10-05",
            "data:image/png;base64,iVBORw0KGgo=",
        ] {
            assert!(may(own, 5000), "{} is refused", own);
        }
        for other in [
            "blob:https://kite.example.com/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
            "blob:http://127.0.0.1:8080/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
            "blob:null/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
            "https://example.com/OpenAlgo.dmg",
            "http://127.0.0.1:8080/export",
            "data:text/html,<script>1</script>",
            "data:application/octet-stream;base64,AAAA",
            "file:///etc/hosts",
        ] {
            assert!(!may(other, 5000), "{} is let through", other);
        }
        // No server of the app's: nothing on this computer is its page.
        assert!(!may("http://127.0.0.1:5000/logs/export", 0));
    }

    /// macOS asks the trader once whether the app may use the folder, in the
    /// bundle's own words.
    #[test]
    fn the_macos_bundle_says_why_it_uses_the_downloads_folder() {
        let info = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Info.plist"));
        let why = info
            .split("<key>NSDownloadsFolderUsageDescription</key>")
            .nth(1)
            .and_then(|after| after.split("</string>").next())
            .unwrap();
        assert!(
            why.contains("OpenAlgo saves the files you export"),
            "{}",
            why
        );
    }
}
