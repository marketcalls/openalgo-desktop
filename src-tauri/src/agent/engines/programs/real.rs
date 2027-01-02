//! The real program behind what is found, which is what is tested, started
//! and told apart from any other.
//!
//! A name on `PATH` is often not the program: a link, a command file npm
//! wrote, a script for Node.js, or a small program of a version manager
//! (volta, asdf, mise, nodenv). The last kind chooses what it runs by files
//! in the folder it is started from and every folder above, so a file put
//! there later would put another program in the place of the one that passed
//! its safety test. None of them is started:
//!
//! - a link is followed to its end;
//! - a script for Node.js is started under the real Node.js;
//! - a command file on Windows is read, not run: its interpreter reads every
//!   argument as text again, and one of OpenAlgo's could become a command;
//! - any other script, and what a version manager chooses, is refused. The
//!   programs themselves are found where the managers keep them
//!   (`super::find`), whose own folders are on no search path;
//! - what a link or a command file leads to on another computer's disk is
//!   refused.

use super::disks::{elsewhere, Disks};
use super::find::SearchPath;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// More than any command file holds.
const LONGEST: u64 = 64 * 1024;

/// How the programs of macOS and Linux begin.
const MAGIC: &[&[u8]] = &[
    b"\x7fELF",
    b"\xcf\xfa\xed\xfe",
    b"\xce\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
];

const NODE: &str = match cfg!(windows) {
    true => "node.exe",
    false => "node",
};

/// The file a path leads to, all links followed.
pub fn real(path: &Path) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}

/// Whether what is in `folder` only chooses between programs: the folders of
/// asdf, mise, nodenv and scoop have the name, volta's and Chocolatey's are
/// known by what is in them.
pub fn chooses(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default();
    let holds = |name: &str| folder.join(name).symlink_metadata().is_ok();
    let marks = ["volta-shim", "volta-shim.exe", "choco.exe"];
    name.eq_ignore_ascii_case("shims") || marks.into_iter().any(holds)
}

fn stem(program: &Path) -> String {
    let stem = program.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

fn refused(program: &Path) -> String {
    format!(
        "OpenAlgo cannot start this copy of {} safely. Enter the path to the program itself.",
        stem(program)
    )
}

/// What starts the program behind `program`, each part by its real path, or
/// why nothing does.
pub fn starts(program: &Path, path: &SearchPath, disks: &Disks) -> Result<Vec<OsString>, String> {
    let beside = program.parent().unwrap_or(Path::new(""));
    let file = real(program).map_err(|_| refused(program))?;
    if !disks.hold(&file) {
        return Err(elsewhere(program));
    }
    let node = || node(beside, path, disks);
    if chooses(beside) || file.parent().is_some_and(chooses) {
        return Err(format!(
            "{} only chooses which {} to run, and can choose another one later. Enter the path to \
             the program itself.",
            program.display(),
            stem(program)
        ));
    }
    let ending = program.extension().unwrap_or_default();
    let found = if ["cmd", "bat"]
        .iter()
        .any(|e| ending.eq_ignore_ascii_case(e))
    {
        behind(program, beside, disks, node)?
    } else if is_native(&file) {
        Some(vec![file.into()])
    } else {
        script(&file, node)?
    };
    found.ok_or_else(|| refused(program))
}

/// The first bytes of a file.
fn head(file: &Path, longest: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(file).ok()?;
    file.take(longest).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn text(file: &Path, longest: u64) -> String {
    String::from_utf8_lossy(&head(file, longest).unwrap_or_default()).into_owned()
}

/// Whether the system runs the file itself. What is neither this nor a
/// script for Node.js it would hand to a shell.
fn is_native(file: &Path) -> bool {
    if cfg!(windows) {
        let ending = file.extension().unwrap_or_default();
        return ["exe", "com"]
            .iter()
            .any(|e| ending.eq_ignore_ascii_case(e));
    }
    let begins = head(file, 4).unwrap_or_default();
    MAGIC.contains(&begins.as_slice())
}

/// The real Node.js: the one beside the engine, else the first on the path.
fn node(beside: &Path, path: &SearchPath, disks: &Disks) -> Result<OsString, String> {
    std::iter::once(beside)
        .chain(path.0.iter().map(PathBuf::as_path))
        .filter(|folder| !chooses(folder))
        .filter_map(|folder| real(&folder.join(NODE)).ok())
        .filter(|node| disks.hold(node))
        .find(|node| stem(node).starts_with("node") && is_native(node))
        .map(OsString::from)
        .ok_or_else(|| {
            "OpenAlgo found this program but not the Node.js that runs it. Install Node.js, then \
             choose Check again."
                .to_string()
        })
}

/// Whether a script's first line asks for Node.js.
fn asks_for_node(first: &str) -> bool {
    let Some(line) = first.strip_prefix("#!") else {
        return false;
    };
    let name = |word: &str| {
        word.rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_string()
    };
    let mut words = line.split_whitespace();
    let program = words.next().map(name).unwrap_or_default();
    let program = match program.as_str() {
        "env" => words
            .find(|word| !word.starts_with('-') && !word.contains('='))
            .map(name)
            .unwrap_or_default(),
        _ => program,
    };
    program == "node" || program == "node.exe"
}

/// A script for Node.js, started under it.
fn script(
    file: &Path,
    node: impl Fn() -> Result<OsString, String>,
) -> Result<Option<Vec<OsString>>, String> {
    if !asks_for_node(text(file, 128).lines().next().unwrap_or_default()) {
        return Ok(None);
    }
    Ok(Some(vec![node()?, file.into()]))
}

/// The files a command file names beside itself, as npm and pnpm write them:
/// `"%dp0%\node_modules\..."`, `"%~dp0\..."`. One that goes on with a drive
/// of its own is beside nothing.
fn named_in(text: &str, folder: &Path) -> Vec<PathBuf> {
    static NAMED: LazyLock<Option<regex::Regex>> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)"%~?dp0%?[\\/]*([^"]+)""#).ok());
    let Some(named) = NAMED.as_ref() else {
        return Vec::new();
    };
    named
        .captures_iter(text)
        .filter_map(|found| found.get(1))
        .filter(|found| !found.as_str().contains(':'))
        .map(|found| {
            let parts = found.as_str().split(['\\', '/']);
            let parts = parts.filter(|part| !part.is_empty() && *part != ".");
            parts.fold(folder.to_path_buf(), |mut path, part| {
                match part {
                    ".." => {
                        path.pop();
                    }
                    part => path.push(part),
                }
                path
            })
        })
        .filter(|file| {
            let name = file.file_name().unwrap_or_default();
            file.is_file() && !name.eq_ignore_ascii_case("node.exe")
        })
        .collect()
}

/// What a command file starts.
fn behind(
    file: &Path,
    beside: &Path,
    disks: &Disks,
    node: impl Fn() -> Result<OsString, String>,
) -> Result<Option<Vec<OsString>>, String> {
    let named: Vec<PathBuf> = named_in(&text(file, LONGEST), beside)
        .iter()
        .filter_map(|file| real(file).ok())
        .collect();
    if let Some(away) = named.iter().find(|file| !disks.hold(file)) {
        return Err(elsewhere(away));
    }
    let ends = |file: &&PathBuf, endings: &[&str]| {
        let ending = file.extension().unwrap_or_default();
        endings.iter().any(|e| ending.eq_ignore_ascii_case(e))
    };
    if let Some(js) = named.iter().find(|f| ends(f, &["js", "mjs", "cjs"])) {
        return Ok(Some(vec![node()?, js.into()]));
    }
    if let Some(exe) = named.iter().find(|f| ends(f, &["exe"])) {
        return Ok(Some(vec![exe.into()]));
    }
    for other in &named {
        if let Some(found) = script(other, &node)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
