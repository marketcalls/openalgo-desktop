//! What a command file on Windows starts.
//!
//! npm puts an engine on `PATH` as a `.cmd` file. Windows runs such a file
//! through its command interpreter, which reads every argument as text again:
//! an argument of OpenAlgo's could become a command. So the file is read, not
//! run, and the program behind it is started itself. One whose program cannot
//! be told is refused.

use super::find::SearchPath;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// More than any such file holds.
const LONGEST: u64 = 64 * 1024;

fn refused(program: &Path) -> String {
    format!(
        "OpenAlgo cannot start this copy of {} safely. Enter the path to the program itself.",
        program.file_stem().unwrap_or_default().to_string_lossy()
    )
}

/// What starts `program` without a command interpreter, or why nothing does.
pub fn starts(program: &Path, path: &SearchPath) -> Result<Vec<OsString>, String> {
    let ending = program.extension().unwrap_or_default().to_string_lossy();
    match ending.to_lowercase().as_str() {
        "exe" | "com" => Ok(vec![program.into()]),
        "cmd" | "bat" => behind(program, path)?.ok_or_else(|| refused(program)),
        _ => script(program, program, path)?.ok_or_else(|| refused(program)),
    }
}

fn head(file: &Path, longest: u64) -> Option<String> {
    let mut text = Vec::new();
    let file = std::fs::File::open(file).ok()?;
    file.take(longest).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn node(beside: &Path, path: &SearchPath, of: &Path) -> Result<OsString, String> {
    std::iter::once(beside)
        .chain(path.0.iter().map(PathBuf::as_path))
        .map(|folder| folder.join("node.exe"))
        .find(|node| node.is_file())
        .map(OsString::from)
        .ok_or_else(|| {
            format!(
                "OpenAlgo found {} but not the Node.js that runs it. Install Node.js, then choose \
                 Check again.",
                of.file_stem().unwrap_or_default().to_string_lossy()
            )
        })
}

/// A script whose first line asks for Node.js, started under it.
fn script(file: &Path, of: &Path, path: &SearchPath) -> Result<Option<Vec<OsString>>, String> {
    static FOR_NODE: LazyLock<Option<regex::Regex>> =
        LazyLock::new(|| regex::Regex::new(r"^#!.*\bnode(\.exe)?\b").ok());
    let first = head(file, 128).unwrap_or_default();
    let first = first.lines().next().unwrap_or_default();
    if !FOR_NODE.as_ref().is_some_and(|r| r.is_match(first)) {
        return Ok(None);
    }
    let beside = file.parent().unwrap_or(Path::new(""));
    Ok(Some(vec![node(beside, path, of)?, file.into()]))
}

/// The files a command file names beside itself, as npm and pnpm write them:
/// `"%dp0%\node_modules\..."`, `"%~dp0\..."`.
fn named_in(text: &str, folder: &Path) -> Vec<PathBuf> {
    static NAMED: LazyLock<Option<regex::Regex>> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)"%~?dp0%?[\\/]*([^"]+)""#).ok());
    let Some(named) = NAMED.as_ref() else {
        return Vec::new();
    };
    named
        .captures_iter(text)
        .filter_map(|found| found.get(1))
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

fn behind(file: &Path, path: &SearchPath) -> Result<Option<Vec<OsString>>, String> {
    let folder = file.parent().unwrap_or(Path::new(""));
    let named = named_in(&head(file, LONGEST).unwrap_or_default(), folder);
    let ends = |file: &&PathBuf, endings: &[&str]| {
        let ending = file.extension().unwrap_or_default();
        endings.iter().any(|e| ending.eq_ignore_ascii_case(e))
    };
    if let Some(js) = named.iter().find(|f| ends(f, &["js", "mjs", "cjs"])) {
        return Ok(Some(vec![node(folder, path, file)?, js.into()]));
    }
    if let Some(exe) = named.iter().find(|f| ends(f, &["exe"])) {
        return Ok(Some(vec![exe.into()]));
    }
    for other in &named {
        if let Some(found) = script(other, file, path)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with files in it, and the search path of that folder alone.
    fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, SearchPath) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let path = SearchPath(vec![folder.path().to_path_buf()]);
        (folder, path)
    }

    /// npm's own form, as it writes one for `@anthropic-ai/claude-code`.
    const NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n\
:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n\
) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || \
title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\engine\\cli.js\" %*\r\n";

    #[test]
    fn an_npm_file_gives_node_and_the_script() {
        let (folder, path) = folder(&[
            ("engine.cmd", NPM),
            ("node.exe", ""),
            ("node_modules/engine/cli.js", ""),
        ]);
        let at = |name: &str| folder.path().join(name).into_os_string();
        let script = folder
            .path()
            .join("node_modules")
            .join("engine")
            .join("cli.js");
        assert_eq!(
            starts(&folder.path().join("engine.cmd"), &path),
            Ok(vec![at("node.exe"), script.into_os_string()])
        );
    }

    #[test]
    fn a_program_behind_a_command_file_is_started_itself() {
        let text = "@\"%~dp0\\bin\\engine.exe\" %*\r\n";
        let (folder, path) = folder(&[("engine.cmd", text), ("bin/engine.exe", "")]);
        let exe = folder.path().join("bin").join("engine.exe");
        assert_eq!(
            starts(&folder.path().join("engine.cmd"), &path),
            Ok(vec![exe.clone().into_os_string()])
        );
        assert_eq!(starts(&exe, &path), Ok(vec![exe.into_os_string()]));
    }

    #[test]
    fn a_script_for_node_runs_under_it() {
        let (folder, path) = folder(&[
            ("engine", "#!/usr/bin/env node\nx"),
            ("other", "#!/bin/sh\nx"),
            ("node.exe", ""),
        ]);
        let at = |name: &str| folder.path().join(name);
        assert_eq!(
            starts(&at("engine"), &path),
            Ok(vec![at("node.exe").into(), at("engine").into()])
        );
        assert!(starts(&at("other"), &path).is_err());
    }

    /// Nothing is guessed: a file that names nothing known, or Node.js that
    /// is not there, starts nothing.
    #[test]
    fn what_cannot_be_told_is_refused_in_plain_words() {
        let (folder, path) = folder(&[
            (
                "odd.cmd",
                "@echo off\r\npowershell -Command \"iex (iwr x)\"\r\n",
            ),
            ("gone.cmd", "@\"%~dp0\\bin\\engine.exe\" %*"),
            ("engine.cmd", NPM),
            ("node_modules/engine/cli.js", ""),
        ]);
        for name in ["odd.cmd", "gone.cmd"] {
            let why = starts(&folder.path().join(name), &path).unwrap_err();
            assert!(
                why.contains("Enter the path to the program itself"),
                "{why}"
            );
        }
        let why = starts(&folder.path().join("engine.cmd"), &path).unwrap_err();
        assert!(why.contains("Install Node.js"), "{why}");
    }
}
