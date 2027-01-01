//! Any other zip: its files by name, and the small text ones in full.

use super::archive::Archive;
use super::{printable, Halt, Refusal, Text};

/// Bytes a text file in the archive may have to be shown.
pub(super) const MOST_SHOWN_BYTES: u64 = 16_000;

pub(super) fn read(archive: &mut Archive<'_>, text: &mut Text) -> Result<(), Refusal> {
    match list(archive, text) {
        Ok(()) | Err(Halt::Enough) => Ok(()),
        Err(Halt::Refused(refusal)) => Err(refusal),
    }
}

fn list(archive: &mut Archive<'_>, text: &mut Text) -> Result<(), Halt> {
    let files = archive.named();
    let most = archive.limits().listed;
    let plural = if files.len() == 1 { "" } else { "s" };
    text.add(&format!(
        "A zip archive of {} file{}:\n",
        files.len(),
        plural
    ))?;
    for file in files.iter().take(most) {
        text.add(&format!(
            "- {} ({} bytes)\n",
            printable(&file.name),
            file.size
        ))?;
    }
    if files.len() > most {
        text.add(&format!("- and {} more\n", files.len() - most))?;
    }
    for file in &files {
        let Some(shown) = archive
            .peek(file.index, MOST_SHOWN_BYTES)?
            .and_then(as_text)
        else {
            continue;
        };
        text.add(&format!(
            "\n--- {} ---\n{}\n",
            printable(&file.name),
            shown.trim_end_matches('\n')
        ))?;
    }
    Ok(())
}

/// The bytes as text, when they are text: an archive inside the archive, a
/// picture or a program is only named.
fn as_text(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.chars().any(crate::agent::attachments::not_text))
}
