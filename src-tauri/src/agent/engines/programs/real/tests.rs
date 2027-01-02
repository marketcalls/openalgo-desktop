use super::*;

/// What a program of this system begins with.
const PROGRAM: &str = "\x7fELF";
const FOR_NODE: &str = "#!/usr/bin/env node\nx";

/// A folder with files in it, and the search path of that folder alone.
fn folder(files: &[(&str, &str)]) -> (Folder, SearchPath) {
    let folder = Folder(tempfile::tempdir().unwrap());
    for (name, text) in files {
        let path = folder.0.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let path = SearchPath(vec![folder.0.path().to_path_buf()]);
    (folder, path)
}

struct Folder(tempfile::TempDir);

/// What starts `program` where all disks are this computer's.
fn starts(program: &Path, path: &SearchPath) -> Result<Vec<OsString>, String> {
    super::starts(program, path, &Disks::now())
}

impl Folder {
    /// A file in it, as the path is written.
    fn at(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.0.path().to_path_buf(), |path, part| path.join(part))
    }

    /// The same, all links followed.
    fn real(&self, name: &str) -> OsString {
        real(&self.at(name)).unwrap().into()
    }
}

/// npm's own form, as it writes one for `@anthropic-ai/claude-code`.
const NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n\
:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n\
) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || \
title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\engine\\cli.js\" %*\r\n";

/// The name of a program's file here.
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn an_npm_file_gives_node_and_the_script() {
    let (folder, path) = folder(&[
        ("engine.cmd", NPM),
        (NODE, PROGRAM),
        ("node_modules/engine/cli.js", ""),
    ]);
    assert_eq!(
        starts(&folder.at("engine.cmd"), &path),
        Ok(vec![
            folder.real(NODE),
            folder.real("node_modules/engine/cli.js")
        ])
    );
}

#[test]
fn a_program_behind_a_command_file_is_started_itself() {
    let text = "@\"%~dp0\\bin\\engine.exe\" %*\r\n";
    let (folder, path) = folder(&[("engine.cmd", text), ("bin/engine.exe", PROGRAM)]);
    let engine = folder.real("bin/engine.exe");
    for name in ["engine.cmd", "bin/engine.exe"] {
        assert_eq!(starts(&folder.at(name), &path), Ok(vec![engine.clone()]));
    }
}

#[test]
fn a_script_for_node_runs_under_the_real_one() {
    let (folder, path) = folder(&[
        ("engine", FOR_NODE),
        ("other", "#!/bin/sh\nx"),
        ("neither", "echo x"),
        (NODE, PROGRAM),
    ]);
    assert_eq!(
        starts(&folder.at("engine"), &path),
        Ok(vec![folder.real(NODE), folder.real("engine")])
    );
    for name in ["other", "neither", "gone"] {
        assert!(starts(&folder.at(name), &path).is_err(), "{name}");
    }
    for (line, asks) in [
        ("#!/usr/bin/env -S node --no-warnings", true),
        ("#!/usr/bin/env A=b node", true),
        ("#! /usr/local/bin/node", true),
        ("#!C:\\nodejs\\node.exe", true),
        ("#!/opt/node/bin/bun", false),
        ("#!/usr/bin/env bash node", false),
        ("#!", false),
        ("node", false),
    ] {
        assert_eq!(asks_for_node(line), asks, "{line}");
    }
}

/// Nothing is guessed: a file that names nothing known, or Node.js that is
/// not there, starts nothing.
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
        let why = starts(&folder.at(name), &path).unwrap_err();
        assert!(
            why.contains("Enter the path to the program itself"),
            "{why}"
        );
    }
    let why = starts(&folder.at("engine.cmd"), &path).unwrap_err();
    assert!(why.contains("Install Node.js"), "{why}");
}

/// A version manager's own small programs choose by the files of the folder
/// they are started from: neither an engine nor the Node.js under one is
/// taken from there.
#[test]
fn what_a_version_manager_chooses_is_never_started() {
    let (engine, volta) = (exe("engine"), exe("volta-shim"));
    let (folder, _) = folder(&[
        (&format!("shims/{engine}"), PROGRAM),
        (&format!("shims/{NODE}"), PROGRAM),
        (&format!("volta/{engine}"), PROGRAM),
        (&format!("volta/{volta}"), PROGRAM),
        (&format!("volta/{NODE}"), PROGRAM),
        ("lib/engine", FOR_NODE),
        (&format!("real/{NODE}"), PROGRAM),
    ]);
    let path = SearchPath(["shims", "volta", "real"].map(|f| folder.at(f)).to_vec());
    for name in ["shims", "volta"] {
        let why = starts(&folder.at(&format!("{name}/{engine}")), &path).unwrap_err();
        assert!(why.contains("can choose another one later"), "{why}");
    }
    assert_eq!(
        starts(&folder.at("lib/engine"), &path),
        Ok(vec![
            folder.real(&format!("real/{NODE}")),
            folder.real("lib/engine")
        ])
    );
}

/// The file a link leads to is started, so that a link put elsewhere later
/// does not change what starts.
#[cfg(unix)]
#[test]
fn a_link_is_followed_to_its_end() {
    use std::os::unix::fs::symlink;
    let (folder, path) = folder(&[
        ("versions/2.1.3", PROGRAM),
        ("volta/volta-shim", PROGRAM),
        ("lib/engine", FOR_NODE),
    ]);
    symlink(folder.at("versions/2.1.3"), folder.at("engine")).unwrap();
    assert_eq!(
        starts(&folder.at("engine"), &path),
        Ok(vec![folder.real("versions/2.1.3")])
    );
    // One that leads to a manager's program is refused, wherever it is.
    symlink(folder.at("volta/volta-shim"), folder.at("other")).unwrap();
    let why = starts(&folder.at("other"), &path).unwrap_err();
    assert!(why.contains("can choose another one later"), "{why}");
    // A Node.js that is such a link is none.
    symlink(folder.at("volta/volta-shim"), folder.at("node")).unwrap();
    assert!(starts(&folder.at("lib/engine"), &path).is_err());
}

/// What a program here leads to on another computer's disk is refused, and a
/// Node.js there is none.
#[test]
fn nothing_leads_to_another_computers_disk() {
    let text = "@\"%~dp0\\share\\engine.exe\" %*\r\n";
    let (folder, _) = folder(&[
        ("engine.cmd", text),
        ("share/engine.exe", PROGRAM),
        ("engine", FOR_NODE),
        (&format!("share/{NODE}"), PROGRAM),
        (&format!("own/{NODE}"), PROGRAM),
    ]);
    let share = PathBuf::from(folder.real("share"));
    let disks = Disks::now().and_shares(&[share]);
    let path = |names: &[&str]| SearchPath(names.iter().map(|name| folder.at(name)).collect());
    for name in ["engine.cmd", "share/engine.exe"] {
        let why = super::starts(&folder.at(name), &path(&[]), &disks).unwrap_err();
        assert!(why.contains("is not on a disk of this computer"), "{why}");
    }
    let script = |path| super::starts(&folder.at("engine"), &path, &disks);
    let why = script(path(&["share"])).unwrap_err();
    assert!(why.contains("Install Node.js"), "{why}");
    let own = folder.real(&format!("own/{NODE}"));
    let engine = folder.real("engine");
    assert_eq!(script(path(&["share", "own"])), Ok(vec![own, engine]));
}

/// What a command file names is beside it, or it is nothing.
#[test]
fn a_command_file_names_no_other_drive() {
    let (folder, _) = folder(&[("inside/cli.js", "")]);
    let beside = folder.0.path();
    let named = |text: &str| named_in(text, beside);
    assert_eq!(named("\"%~dp0\\inside\\cli.js\"").len(), 1);
    assert!(named("\"%~dp0\\Z:\\inside\\cli.js\"").is_empty());
    #[cfg(unix)]
    {
        std::fs::create_dir(beside.join("Z:")).unwrap();
        std::fs::write(beside.join("Z:").join("cli.js"), "").unwrap();
        assert!(named("\"%~dp0\\Z:\\cli.js\"").is_empty());
    }
}
