//! Saving a card of the Agent's answer as a picture or a PDF (web
//! openalgo#2613).
//!
//! In a browser the page hands the file to the browser's downloads. The app
//! window has none (the web view on macOS drops a download link), so the
//! page hands the bytes to this command and the trader picks the place in
//! the system's own save window. The page never names a path, and only a
//! PNG or a PDF is written.

use super::{require_app_window, require_user, ShellState};
use crate::error::{AppError, Result};
use base64::Engine;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

/// The largest card accepted. A tall answer card at twice its size on
/// screen is a few MB.
const MAX_BYTES: usize = 32 * 1024 * 1024;
/// The longest file name offered in the save window.
const MAX_NAME: usize = 120;

const NOT_A_CARD: &str = "This card could not be saved.";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Png,
    Pdf,
}

impl Kind {
    /// What the bytes are, by their first ones, whatever the name says.
    fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(b"%PDF-") {
            Some(Self::Pdf)
        } else {
            None
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Pdf => "pdf",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG image",
            Self::Pdf => "PDF document",
        }
    }
}

/// A card the page drew, checked: its bytes are a PNG or a PDF and its name
/// is a plain file name of that kind.
#[derive(Debug)]
struct CardFile {
    name: String,
    kind: Kind,
    bytes: Vec<u8>,
}

impl CardFile {
    fn read(name: &str, data: &str) -> Result<Self> {
        let refused = || AppError::Validation(NOT_A_CARD.into());
        if data.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err(AppError::Validation(
                "This card is too large to save.".into(),
            ));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| refused())?;
        let kind = Kind::of(&bytes).ok_or_else(refused)?;
        let stem = name
            .strip_suffix(kind.extension())
            .and_then(|s| s.strip_suffix('.'))
            .ok_or_else(refused)?;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if stem.is_empty() || name.len() > MAX_NAME || !stem.chars().all(plain) {
            return Err(refused());
        }
        Ok(Self {
            name: name.to_string(),
            kind,
            bytes,
        })
    }

    /// Write the file where the trader chose. The log names the cause only:
    /// a path carries the computer's user name.
    fn write(&self, path: &std::path::Path) -> Result<()> {
        std::fs::write(path, &self.bytes).map_err(|e| {
            tracing::warn!("A card could not be saved: {}", e.kind());
            AppError::Validation(
                "This card could not be saved there. Choose another folder and try again.".into(),
            )
        })
    }
}

/// Where the trader wants the file, or none when they closed the window.
async fn chosen_path(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    file: &CardFile,
) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Save this card")
        .set_file_name(&file.name)
        .add_filter(file.kind.label(), &[file.kind.extension()]);
    if let Ok(downloads) = app.path().download_dir() {
        dialog = dialog.set_directory(downloads);
    }
    dialog.save_file(move |path| {
        let _ = tx.send(path);
    });
    rx.await.ok().flatten()?.into_path().ok()
}

/// Save a card the page drew. `data` is the file in base64. Answers `saved`,
/// or `cancelled` when the trader closed the save window.
#[tauri::command]
pub async fn save_card(
    app: AppHandle,
    window: tauri::WebviewWindow,
    shell: State<'_, ShellState>,
    name: String,
    data: String,
) -> Result<&'static str> {
    require_user(&shell.ctx)?;
    require_app_window(
        &window,
        &shell.ctx,
        "Saving a card",
        "This works only in the OpenAlgo Desktop window on this computer.",
    )?;
    let file = CardFile::read(&name, &data)?;
    drop(data);
    let Some(path) = chosen_path(&app, &window, &file).await else {
        return Ok("cancelled");
    };
    tokio::task::spawn_blocking(move || file.write(&path))
        .await
        .map_err(|e| AppError::Internal(format!("saving a card: {}", e)))??;
    Ok("saved")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn encoded(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn a_card_is_saved_as_the_bytes_the_page_drew() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in [("openalgo-nifty.png", PNG), ("funds.pdf", b"%PDF-1.4\nx")] {
            let file = CardFile::read(name, &encoded(bytes)).unwrap();
            assert_eq!(file.name, name);
            let path = dir.path().join(name);
            file.write(&path).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    /// The page names no path and no other kind of file: the bytes decide,
    /// and the name has to agree with them.
    #[test]
    fn only_a_png_or_a_pdf_with_a_plain_name_is_saved() {
        for (name, bytes) in [
            ("run.png", b"#!/bin/sh\n".as_slice()),
            ("card.pdf", PNG),
            ("card.sh", PNG),
            ("../card.png", PNG),
            ("/tmp/card.png", PNG),
            ("C:card.png", PNG),
            ("card.exe.png", PNG),
            (".png", PNG),
            ("png", PNG),
            ("", PNG),
        ] {
            let e = CardFile::read(name, &encoded(bytes)).unwrap_err();
            assert_eq!(
                e.to_string(),
                AppError::Validation(NOT_A_CARD.into()).to_string()
            );
        }
        assert!(CardFile::read("card.png", "not base64").is_err());
        let long = format!("{}.png", "a".repeat(MAX_NAME));
        assert!(CardFile::read(&long, &encoded(PNG)).is_err());
    }

    /// Refused by its length, before anything is decoded.
    #[test]
    fn a_card_over_the_size_limit_is_refused() {
        let data = "A".repeat(MAX_BYTES.div_ceil(3) * 4 + 4);
        let e = CardFile::read("card.png", &data).unwrap_err();
        assert!(e.to_string().contains("too large"), "{}", e);
    }

    #[test]
    fn a_place_that_cannot_be_written_is_told_without_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = CardFile::read("card.png", &encoded(PNG)).unwrap();
        let e = file.write(&dir.path().join("gone").join("card.png"));
        let text = e.unwrap_err().to_string();
        assert!(text.contains("Choose another folder"), "{}", text);
        assert!(!text.contains("gone"), "{}", text);
    }

    /// The app's own page may call it; the bundled start-up page may not.
    #[test]
    fn only_the_apps_own_page_is_granted_the_command() {
        assert!(super::super::REMOTE_APP_PERMISSIONS.contains(&"allow-save-card"));
        assert!(!include_str!("../../capabilities/default.json").contains("save-card"));
    }
}
