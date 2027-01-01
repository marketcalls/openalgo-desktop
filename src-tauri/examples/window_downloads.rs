//! Whether a page in the app window can save a file, in a real web view: the
//! three ways the pages save (an export made on the page and let go at once,
//! a chart's picture, an export of the server).
//!
//! On macOS through the window's own download handler, and then two files no
//! page of the app makes, which are refused without a word, and an export the
//! folder does not take, which the trader is told about. On Linux the web
//! view saves by itself, as in the app. No app data, no server of the app's.
//!
//! CI runs it with a home folder of its own: `HOME=<new folder>
//! window_downloads <the same folder>`. It writes to that home and to
//! nothing else.

#[cfg(not(unix))]
fn main() {
    println!("Not on Windows: an app built for tests does not load there.");
}

#[cfg(unix)]
fn main() {
    unix::main();
}

#[cfg(unix)]
mod unix {
    #[cfg(target_os = "macos")]
    use openalgo_desktop_lib::commands::downloads;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    const PAGE: &str = r#"<!doctype html><title>downloads</title><script>
function save(href, name) {
  const a = document.createElement('a')
  a.href = href
  a.download = name
  a.click()
}
setTimeout(() => {
  const made = URL.createObjectURL(new Blob(['Symbol,Qty\nSBIN,10\n'], { type: 'text/csv' }))
  save(made, 'orderbook.csv')
  URL.revokeObjectURL(made)
}, 200)
setTimeout(() => {
  const chart = document.createElement('canvas')
  chart.width = chart.height = 8
  save(chart.toDataURL('image/png'), 'SBIN-5m.png')
}, 1200)
setTimeout(() => save('/export', ''), 2200)
setTimeout(() => save('data:image/png;base64,iVBORw0KGgo=', 'SBIN-5m.png'), 3200)
const rest = setInterval(async () => {
  if ((await (await fetch('/saved')).text()) !== 'yes') return
  clearInterval(rest)
  save('data:application/octet-stream;base64,AAAA', 'refused.bin')
  save('data:image/png;base64,AAAA', 'refused.command')
  setTimeout(() => save('/export?closed', ''), 1000)
}, 300)
</script>"#;

    /// What each way of saving leaves in Downloads, and how the file begins.
    const SAVED: [(&str, &[u8]); 4] = [
        ("orderbook.csv", b"Symbol,Qty\nSBIN,10\n"),
        ("SBIN-5m.png", b"\x89PNG\r\n\x1a\n"),
        // The same name again keeps the first.
        ("SBIN-5m (1).png", b"\x89PNG\r\n\x1a\n"),
        ("logs.csv", b"Time,Order\n"),
    ];

    /// A page and its exports, on a port of its own. Before it answers the
    /// last export it takes the right to write to `folder` away.
    fn serve(folder: PathBuf) -> std::io::Result<u16> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut asked = String::new();
                let mut lines = BufReader::new(&stream);
                let _ = lines.read_line(&mut asked);
                let mut line = String::new();
                while lines.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                if asked.starts_with("GET /export?closed") {
                    let closed = std::fs::Permissions::from_mode(0o500);
                    let _ = std::fs::set_permissions(&folder, closed);
                }
                let (kind, body) = if asked.starts_with("GET /export") {
                    let kind = "text/csv\r\nContent-Disposition: attachment; filename=logs.csv";
                    (kind, "Time,Order\n")
                } else if asked.starts_with("GET /saved") {
                    let saved = missing(&folder).is_empty();
                    ("text/plain", if saved { "yes" } else { "no" })
                } else {
                    ("text/html", PAGE)
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Ok(port)
    }

    /// The home folder named on the command line, when it is this process's:
    /// nobody's own Downloads folder is written to by mistake.
    fn downloads_folder() -> Result<PathBuf, String> {
        let named = std::env::args_os().nth(1).map(PathBuf::from);
        let home = std::env::var_os("HOME").map(PathBuf::from);
        match (named, home) {
            (Some(named), Some(home)) if named == home => {
                let folder = home.join("Downloads");
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                // Where Linux reads which folder is the trader's Downloads.
                let dirs = home.join(".config");
                std::fs::create_dir_all(&dirs).map_err(|e| e.to_string())?;
                let named = "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n";
                std::fs::write(dirs.join("user-dirs.dirs"), named).map_err(|e| e.to_string())?;
                match std::fs::read_dir(&folder).map(|mut files| files.next().is_none()) {
                    Ok(true) => Ok(folder),
                    _ => Err(format!("{} is not empty", folder.display())),
                }
            }
            _ => Err("Start it as HOME=<new folder> window_downloads <the same folder>".into()),
        }
    }

    fn missing(folder: &Path) -> Vec<&'static str> {
        let there = |(name, start): &(&str, &[u8])| {
            std::fs::read(folder.join(name)).is_ok_and(|file| file.starts_with(start))
        };
        SAVED
            .iter()
            .filter(|file| !there(file))
            .map(|(name, _)| *name)
            .collect()
    }

    /// How often the trader was told that a file was not saved.
    type Told = Arc<AtomicUsize>;

    /// The window, saving as the app's own does (`desktop::open_main_window`).
    fn open(app: &tauri::App, port: u16, told: Told) -> tauri::Result<()> {
        let page = format!("http://127.0.0.1:{port}/");
        let page = WebviewUrl::External(page.parse().map_err(tauri::Error::InvalidUrl)?);
        let window = WebviewWindowBuilder::new(app, "main", page).visible(false);
        #[cfg(target_os = "macos")]
        let window = window.on_download(downloads::handler(
            move || port,
            move |_| {
                told.fetch_add(1, Ordering::SeqCst);
            },
        ));
        #[cfg(not(target_os = "macos"))]
        drop(told);
        window.build()?;
        Ok(())
    }

    /// Whether everything happened as it should, once it has or after a
    /// minute.
    fn went_right(folder: &Path, told: &AtomicUsize) -> bool {
        let asks = cfg!(target_os = "macos");
        let until = Instant::now() + Duration::from_secs(60);
        let done = || missing(folder).is_empty() && (!asks || told.load(Ordering::SeqCst) > 0);
        while !done() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
        let missing = missing(folder);
        let refused = ["refused.bin", "refused.command"]
            .iter()
            .all(|name| !folder.join(name).exists());
        let told = told.load(Ordering::SeqCst);
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let names: Vec<_> = files.map(|file| file.file_name()).collect();
        println!("In the folder: {names:?}");
        println!("Not saved: {missing:?}; the other files refused: {refused}; told: {told}");
        missing.is_empty() && (!asks || (refused && told == 1))
    }

    fn run() -> Result<(), String> {
        let folder = downloads_folder()?;
        let port = serve(folder.clone()).map_err(|e| e.to_string())?;
        let told = Told::default();
        let tell = told.clone();
        let app = tauri::Builder::<tauri::Wry>::new()
            .setup(move |app| Ok(open(app, port, tell)?))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .map_err(|e| e.to_string())?;
        let handle = app.handle().clone();
        std::thread::spawn(move || handle.exit(i32::from(!went_right(&folder, &told))));
        app.run(|_, _| {});
        Ok(())
    }

    pub fn main() {
        if let Err(why) = run() {
            println!("{why}");
            std::process::exit(2);
        }
    }
}
