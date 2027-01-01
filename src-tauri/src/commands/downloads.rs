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

/// A page that saves a file, and the server it has to belong to.
#[derive(Clone, Copy)]
struct Asked<'a> {
    /// The page the window shows.
    page: &'a Url,
    /// Where the file comes from.
    from: &'a Url,
    /// The port the app's server is bound to, 0 while it is not.
    live: u16,
    development: bool,
}

impl Asked<'_> {
    /// Whether the window may save the file: only while it shows a page of
    /// the app's own, and then what that page made itself or a file of the
    /// app's server. A broker's sign-in page opens in this window too and
    /// saves nothing. A chart is saved from its picture's own address, which
    /// names no page, so the page shown is what decides for it.
    fn may_save(self) -> bool {
        let own = |url: &Url| app_page(url, self.live, self.development);
        own(self.page)
            && match self.from.scheme() {
                "blob" => Url::parse(self.from.path()).is_ok_and(|page| own(&page)),
                "data" => picture(self.from),
                _ => own(self.from),
            }
    }
}

fn picture(from: &Url) -> bool {
    from.scheme() == "data" && from.path().starts_with("image/png;")
}

/// The main window's download handler. `live` answers the server's port.
pub fn handler<R: Runtime>(
    live: impl Fn() -> u16 + Send + Sync + 'static,
    not_saved: impl Fn(&Webview<R>) + Send + Sync + 'static,
) -> impl Fn(Webview<R>, DownloadEvent<'_>) -> bool + Send + Sync + 'static {
    let may_save = move |view: &Webview<R>, from: &Url| {
        view.url().is_ok_and(|page| {
            let asked = Asked {
                page: &page,
                from,
                live: live(),
                development: cfg!(debug_assertions),
            };
            asked.may_save()
        })
    };
    move |view, event| match event {
        DownloadEvent::Requested { url, destination } => {
            // A picture is saved as one, whatever name the page gave it.
            let named = !picture(&url) || destination.extension().is_some_and(|e| e == "png");
            let ok = named && may_save(&view, &url);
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
        } if may_save(&view, &url) => {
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

    const PAGE: &str = "http://127.0.0.1:5000/orderbook";
    const CHART: &str = "data:image/png;base64,iVBORw0KGgo=";
    const EXPORT: &str = "http://127.0.0.1:5000/logs/export?start_date=2026-10-05";
    const MADE: &str = "blob:http://127.0.0.1:5000/0b3e8ea7-54e7-4326-85a3-27e80ceed71c";

    fn may(page: &str, from: &str, live: u16) -> bool {
        let asked = Asked {
            page: &Url::parse(page).unwrap(),
            from: &Url::parse(from).unwrap(),
            live,
            development: false,
        };
        asked.may_save()
    }

    #[test]
    fn a_page_of_the_app_saves_its_own_files_only() {
        for own in [
            MADE,
            EXPORT,
            CHART,
            "blob:http://localhost:5000/0b3e8ea7-54e7-4326-85a3-27e80ceed71c",
        ] {
            assert!(may(PAGE, own, 5000), "{} is refused", own);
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
            assert!(!may(PAGE, other, 5000), "{} is let through", other);
        }
    }

    /// A picture's address names no page, so a sign-in page could save one.
    #[test]
    fn no_other_page_in_the_window_saves_anything() {
        for page in [
            "https://kite.example.com/connect/login",
            "http://127.0.0.1:8080/",
            "about:blank",
        ] {
            for from in [MADE, EXPORT, CHART] {
                assert!(!may(page, from, 5000), "{} saves {}", page, from);
            }
        }
        // No server of the app's: nothing on this computer is its page.
        for from in [MADE, EXPORT, CHART] {
            assert!(!may(PAGE, from, 0), "{}", from);
        }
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
