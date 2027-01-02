//! The environment of a started program, built name by name.
//!
//! Nothing is copied by leaving things out: a program gets the names below
//! that this process has, the switches its engine sets and nothing else, so
//! no key, token or setting of OpenAlgo's or of the shell it was started from
//! can reach a vendor's program. `PATH` is the search path the program was
//! found on (`super::find`), and the folder for temporary files is the
//! program's own.
//!
//! An AppImage starts with paths into its own mounted folder in front of the
//! trader's: a program that took its libraries or its tools from there would
//! be a different program than the one tested, and would break when the app
//! quits. None of the variables that carry them are on the list, and `PATH`
//! loses what is inside that folder.
//!
//! These variables are read by the desktop app beside the ones CLAUDE.md
//! names, and only to be handed on: none of them is a setting of OpenAlgo's.

use super::disks::Disks;
use super::mark::{self, Mark};
use crate::agent::engines::spec::Spec;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The names a program may have from this process, beside `LC_*` and its
/// engine's own folder variable.
const HANDED_ON: &[&str] = &[
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SystemRoot",
    "ComSpec",
    "PATHEXT",
    "SystemDrive",
    "LANG",
    "TERM",
    "USER",
    "LOGNAME",
    "USERNAME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
];
const TEMPORARY: [&str; 3] = ["TMPDIR", "TEMP", "TMP"];

/// What is around this process, as far as it is looked at: its variables and
/// the computer's disks. Tests make their own.
#[derive(Clone)]
pub struct Surroundings {
    variables: Vec<(String, OsString)>,
    /// The disk the system is on, where an administrator's settings are.
    pub system: PathBuf,
    /// Folders that are another computer's, for a test.
    #[cfg(test)]
    pub shares: Vec<PathBuf>,
}

impl Surroundings {
    /// What this process was started with.
    pub fn of_this_app() -> Self {
        Self::with(
            std::env::vars_os()
                .filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
                .collect(),
        )
    }

    fn with(variables: Vec<(String, OsString)>) -> Self {
        Self {
            variables,
            system: PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }),
            #[cfg(test)]
            shares: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn of(given: &[(&str, &OsStr)]) -> Self {
        Self::with(
            given
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_os_string()))
                .collect(),
        )
    }

    /// The disks there are now. Blocks for a moment.
    pub fn disks(&self) -> Disks {
        let disks = Disks::now();
        #[cfg(test)]
        let disks = disks.and_shares(&self.shares);
        disks
    }

    /// Windows takes no notice of a name's case.
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        let same = |n: &str| match cfg!(windows) {
            true => n.eq_ignore_ascii_case(name),
            false => n == name,
        };
        self.variables
            .iter()
            .find(|(n, v)| same(n) && !v.is_empty())
            .map(|(_, v)| v.as_os_str())
    }

    /// The trader's home folder.
    pub fn home(&self) -> Option<PathBuf> {
        let names = match cfg!(windows) {
            true => ["USERPROFILE", "HOME"],
            false => ["HOME", "USERPROFILE"],
        };
        names
            .iter()
            .find_map(|n| self.get(n))
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    /// The folders of `PATH`, without those of the AppImage this is.
    pub fn path(&self) -> Vec<PathBuf> {
        let mounted = self.mounted();
        std::env::split_paths(self.get("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .filter(|p| mounted.as_ref().is_none_or(|m| !p.starts_with(m)))
            .collect()
    }

    /// The folder an AppImage is mounted at while it runs, which its runtime
    /// names beside `APPIMAGE`.
    fn mounted(&self) -> Option<PathBuf> {
        self.get("APPIMAGE")?;
        Some(PathBuf::from(self.get("APPDIR")?)).filter(|p| p.parent().is_some())
    }
}

/// The environment of one program.
pub type Environment = Vec<(OsString, OsString)>;

/// The environment for a program of `spec` (none: the trader's own shell,
/// asked for its `PATH`).
pub fn for_program(
    spec: Option<&Spec>,
    here: &Surroundings,
    path: &OsStr,
    temporary: &Path,
    mark: &Mark,
) -> Environment {
    let kept_out = |name: &str| {
        spec.is_some_and(|s| s.keeps_out.iter().any(|out| out.eq_ignore_ascii_case(name)))
    };
    let locale = here
        .variables
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| name.starts_with("LC_"));
    let mut given: Environment = HANDED_ON
        .iter()
        .copied()
        .chain(spec.and_then(|s| s.home_env))
        .chain(locale)
        .filter(|name| !kept_out(name))
        .filter_map(|name| Some((OsString::from(name), here.get(name)?.to_os_string())))
        .collect();
    given.push(("PATH".into(), path.to_os_string()));
    given.extend(TEMPORARY.map(|name| (name.into(), temporary.into())));
    given.push((mark::ENV.into(), mark.as_str().into()));
    let switches = spec.map_or(&[][..], |s| s.switches);
    given.extend(switches.iter().map(|(n, v)| (n.into(), v.into())));
    given
}
