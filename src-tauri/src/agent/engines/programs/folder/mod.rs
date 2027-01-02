//! The private folders a program works in.
//!
//! Under one root that only this account can open, in a folder that is this
//! account's alone where the system has one (`system::shared`), never the
//! app's data folder (its databases are no neighbours for a vendor's program)
//! and never the trader's documents. Below it one folder per data folder, so
//! that two copies of the app do not clear each other's. A folder that is
//! there already is used only when it is this account's and lets in nobody
//! else.
//!
//! Each start gets an empty working folder and, apart from it, a folder for
//! what it is given (its instructions, its temporary files). Both are gone
//! when it has ended, or at the next start of the app after a crash.
//!
//! An engine looks from its working folder upwards for files with
//! instructions and settings, and obeys them. So nothing is started while a
//! folder from the root up holds one ([`Root::nothing_to_obey`], which
//! [`super::Programs`] asks itself before every start).

use super::env::Surroundings;
use super::mark::Mark;
use super::real::real;
use crate::agent::engines::spec::Spec;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

/// Why there is no folder to work in, as the trader reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoFolder(pub String);

/// How often and how long a folder is tried to be removed: on Windows a file
/// of a program that has just ended can still be held for a moment.
const REMOVE_TRIES: u32 = 40;
const REMOVE_EVERY: Duration = Duration::from_millis(100);

/// Where the folders of this copy of the app are.
#[derive(Debug, Clone)]
pub struct Root {
    shared: PathBuf,
    own: PathBuf,
    /// The trader's home.
    home: Option<PathBuf>,
    /// The engines whose files of instructions are looked for.
    specs: &'static [&'static Spec],
}

/// Twelve hex digits that stand for `text` in a folder's name.
fn short(text: &[u8]) -> String {
    hex::encode(&Sha256::digest(text)[..6])
}

impl Root {
    /// The root for the app that works in `data`, and the engines it starts.
    pub fn of(data: &Path, here: &Surroundings, specs: &'static [&'static Spec]) -> Option<Self> {
        Some(Self::under(system::shared(here)?, data, here.home(), specs))
    }

    /// The root under a given folder (a test's own).
    pub fn under(
        shared: PathBuf,
        data: &Path,
        home: Option<PathBuf>,
        specs: &'static [&'static Spec],
    ) -> Self {
        let own = shared.join(short(data.as_os_str().as_encoded_bytes()));
        Self {
            shared,
            own,
            home,
            specs,
        }
    }

    fn ready(&self) -> Result<&Path, NoFolder> {
        for folder in [&self.shared, &self.own] {
            system::private(folder).map_err(|why| {
                tracing::error!(
                    "An engine's folder {} is not usable: {}",
                    folder.display(),
                    why
                );
                NoFolder(format!(
                    "OpenAlgo needs a private folder for AI engines at {}, and could not make \
                     it one that only you can open. Remove it if it is there, check that the disk \
                     is not full, then try again.",
                    folder.display()
                ))
            })?;
        }
        Ok(&self.own)
    }

    /// The folders for one start. `of` names what it is for: the same words
    /// give the same working folder each time, which an engine needs to go on
    /// with a chat. It is emptied first.
    pub fn open(&self, of: &str, mark: &Mark) -> Result<Folders, NoFolder> {
        let own = self.ready()?;
        let folders = Folders {
            work: own.join(format!("w-{}", short(of.as_bytes()))),
            given: own.join(format!("{GIVEN}{}", mark.as_str())),
        };
        let made = remove(&folders.work)
            .and_then(|()| system::private(&folders.work))
            .and_then(|()| system::private(&folders.given))
            .and_then(|()| system::private(&folders.temporary()));
        made.map_err(|why| {
            tracing::error!("An engine's working folder could not be made: {}", why);
            folders.clear();
            NoFolder(
                "OpenAlgo could not make an empty folder for the AI engine to work in. Check \
                 that the disk is not full, then try again."
                    .into(),
            )
        })?;
        Ok(folders)
    }

    /// Nothing, or why no program is started: a file or folder above the root
    /// whose name one of the engines obeys.
    pub fn nothing_to_obey(&self) -> Result<(), NoFolder> {
        let found = self.obeyed_above().map_err(|why| {
            tracing::error!("The folders above an engine's are not known: {}", why);
            NoFolder(
                "OpenAlgo could not check the folders above the AI engines' own, so it started \
                 none. Try again."
                    .into(),
            )
        })?;
        let Some(path) = found else {
            return Ok(());
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let folder = path.parent().unwrap_or(Path::new("")).display();
        Err(NoFolder(format!(
            "The folder {folder} holds {name}. AI engines follow what it says, also when OpenAlgo \
             starts them, so OpenAlgo starts none while it is there. Move it into the project it \
             belongs to, or give it another name, then try again."
        )))
    }

    /// The first file or folder with a name an engine obeys in the root or a
    /// folder above it, as the path is written and as its links lead. The
    /// system is asked for each name, so it decides whether `claude.md` is
    /// `CLAUDE.md`. An engine's own settings folder in the trader's home is
    /// loaded wherever it runs, and is not looked for.
    fn obeyed_above(&self) -> io::Result<Option<PathBuf>> {
        let home = self.home.as_deref().and_then(|home| real(home).ok());
        let leads = real(&self.own)?;
        for folder in self.own.ancestors().chain(leads.ancestors()) {
            let at_home = home.is_some() && real(folder).ok() == home;
            let own = |name: &str| {
                let mut own = self.specs.iter().flat_map(|s| s.own_folders);
                at_home && own.any(|own| *own == name)
            };
            for name in self.specs.iter().flat_map(|s| s.markers) {
                let path = folder.join(name);
                match path.symlink_metadata() {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                    Ok(_) if own(name) => {}
                    Ok(_) => return Ok(Some(path)),
                }
            }
        }
        Ok(None)
    }

    /// What an app that ended without ending its programs left: their marks,
    /// by the folders that are still there.
    pub fn left_behind(&self) -> Vec<Mark> {
        self.entries()
            .filter_map(|name| Mark::read(name.strip_prefix(GIVEN)?))
            .collect()
    }

    /// Remove every folder of this copy of the app, where they are this
    /// account's own. Only while none of its programs runs.
    pub fn clear(&self) {
        let names: Vec<String> = self.entries().collect();
        for name in names {
            if let Err(e) = remove(&self.own.join(name)) {
                tracing::warn!("An engine's folder could not be removed: {}", e);
            }
        }
    }

    fn entries(&self) -> impl Iterator<Item = String> {
        let usable = system::is_private(&self.shared) && system::is_private(&self.own);
        usable
            .then(|| std::fs::read_dir(&self.own).ok())
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
    }
}

const GIVEN: &str = "g-";

/// The folders of one start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Where it works: empty.
    pub work: PathBuf,
    /// What it is given.
    pub given: PathBuf,
}

impl Folders {
    pub fn temporary(&self) -> PathBuf {
        self.given.join("tmp")
    }

    /// Write a file the program is given, for this account only.
    pub fn give(&self, name: &str, text: &str) -> io::Result<PathBuf> {
        let path = self.given.join(name);
        system::write_private(&path, text)?;
        Ok(path)
    }

    /// Remove both, trying for a moment while something still holds them.
    pub fn clear(&self) {
        for folder in [&self.work, &self.given] {
            if let Err(e) = remove(folder) {
                tracing::warn!("An engine's folder could not be removed: {}", e);
            }
        }
    }
}

/// Remove a folder and what is in it, or whatever else has its name. A link
/// is removed, not followed. Blocks for up to a few seconds.
fn remove(path: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        let removed = match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => Err(e),
            Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
            Ok(_) => std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path)),
        };
        tries += 1;
        match removed {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if tries >= REMOVE_TRIES => return Err(e),
            Err(_) => std::thread::sleep(REMOVE_EVERY),
        }
    }
}

#[cfg(test)]
mod tests;
