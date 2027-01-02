//! Finding an engine's program and asking for its version.
//!
//! It is looked for on `PATH`, on the `PATH` the trader's login shell sets up
//! (an app started from the Dock or a desktop file has neither Homebrew nor
//! npm on its own) and in the folders vendors and package managers install
//! to, in that order; or at the one path the trader gives. The engine is the
//! first copy that answers `--version` as that engine and is new enough. A
//! program of the same name that answers as something else is not used.
//!
//! What is asked, and started later, is the real program behind a name
//! (`super::real`). A version manager's folder of programs that only choose
//! between others is on no search path, so an engine finds none there either;
//! the folders the manager keeps the programs themselves in are.
//!
//! Everything here is on a disk of this computer (`super::disks`): a folder of
//! `PATH` on another one's is not looked into, and a path there is refused
//! before it is touched.
//!
//! No path inside an engine's own settings folder is opened, started or
//! looked at, also when the trader gives it: its sign-in is there.

use super::disks::{elsewhere, Disks};
use super::env::{self, Surroundings};
use super::{guard, real, short, Command, Errand, Why};
use crate::agent::engines::managed;
use crate::agent::engines::spec::{Spec, Version};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where package managers put a program, beside each engine's own folders.
#[cfg(not(windows))]
const SHARED_FOLDERS: &[&str] = &["~/.npm-global/bin", "~/.bun/bin"];
#[cfg(windows)]
const SHARED_FOLDERS: &[&str] = &[];
/// Where the version managers nvm, nodenv, asdf, mise and volta keep the
/// programs themselves: in the `bin` folder of each version of each tool.
#[cfg(not(windows))]
const MANAGED: &[&str] = &[
    "~/.nvm/versions/node",
    "~/.nodenv/versions",
    "~/.asdf/installs",
    "~/.local/share/mise/installs",
    "~/.volta/tools/image/packages",
    "~/.volta/tools/image/node",
];
#[cfg(windows)]
const MANAGED: &[&str] = &[];
/// How deep below such a folder a `bin` folder is: a tool and its version, or
/// an npm scope and a package.
const MANAGED_DEPTH: u32 = 2;
/// The most folders of one of them that are looked into.
const MANAGED_FOLDERS: usize = 200;
#[cfg(not(windows))]
const SYSTEM_FOLDERS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];
#[cfg(windows)]
const SYSTEM_FOLDERS: &[&str] = &[];

const LOGIN_SHELL_SECONDS: u64 = 5;
const VERSION_SECONDS: u64 = 8;
const LONGEST_PATH: usize = 4096;
/// The look at a program's file went wrong.
const UNREAD: &str = "OpenAlgo could not read this program's file. Choose Check again.";
/// Files that are a secret by their name, wherever they are.
const SECRET_NAMES: &[&str] = &[
    "credential",
    "token",
    "secret",
    "auth.json",
    ".env",
    "id_rsa",
];

/// The folders programs are looked for in, which is also the `PATH` every
/// one of them gets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPath(pub Vec<PathBuf>);

impl SearchPath {
    fn of(folders: impl IntoIterator<Item = PathBuf>, disks: &Disks) -> Self {
        let mut kept: Vec<PathBuf> = Vec::new();
        for folder in folders {
            // A name `PATH` cannot carry would spoil the rest of it.
            let fits = std::env::join_paths([&folder]).is_ok() && disks.hold(&folder);
            if fits && !kept.contains(&folder) && !real::chooses(&folder) {
                kept.push(folder);
            }
        }
        Self(kept)
    }

    pub fn joined(&self) -> OsString {
        std::env::join_paths(&self.0).unwrap_or_default()
    }
}

/// Where the trader's folders are, for a template of a [`Spec`].
fn folder_of(template: &str, here: &Surroundings) -> Option<PathBuf> {
    let (base, rest) = template.split_once('/')?;
    let roaming = |name: &str, otherwise: &str| {
        here.get(name)
            .map(PathBuf::from)
            .or_else(|| Some(here.home()?.join("AppData").join(otherwise)))
    };
    let base = match base {
        "~" => here.home()?,
        "%APPDATA%" => roaming("APPDATA", "Roaming")?,
        "%LOCALAPPDATA%" => roaming("LOCALAPPDATA", "Local")?,
        "" => return Some(PathBuf::from(template)),
        _ => return None,
    };
    Some(rest.split('/').fold(base, |path, part| path.join(part)))
}

fn folders_of(spec: &Spec, here: &Surroundings) -> Vec<PathBuf> {
    let templates = match cfg!(windows) {
        true => spec.folders_windows,
        false => spec.folders_unix,
    };
    templates
        .iter()
        .filter_map(|t| folder_of(t, here))
        .collect()
}

/// What is in a folder, the newest version first.
fn newest_first(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(Option<Version>, String)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            // `latest` and the like are links to the versions beside them.
            let name = entry.file_name().into_string().ok()?;
            entry.file_type().ok()?.is_dir().then(|| {
                let version = Version::read(name.strip_prefix('v').unwrap_or(&name));
                (version, name)
            })
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(MANAGED_FOLDERS);
    let names = found.into_iter().map(|(_, name)| name);
    names.map(|name| folder.join(name)).collect()
}

/// The `bin` folders below one of [`MANAGED`].
fn bins(folder: &Path, depth: u32) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for below in newest_first(folder) {
        let bin = below.join("bin");
        if bin.is_dir() {
            found.push(bin);
        } else if depth > 1 {
            found.extend(bins(&below, depth - 1));
        }
    }
    found
}

/// Where version managers keep an engine's program, or a Node.js.
fn managed_folders(specs: &[&Spec], here: &Surroundings, disks: &Disks) -> Vec<PathBuf> {
    let names: Vec<&str> = specs.iter().flat_map(|s| s.names).copied().collect();
    let wanted = |folder: &PathBuf| {
        let mut wanted = names.iter().chain(&["node"]);
        wanted.any(|name| is_program(&folder.join(name)))
    };
    MANAGED
        .iter()
        .filter_map(|t| folder_of(t, here))
        .filter(|folder| disks.hold(folder))
        .flat_map(|folder| bins(&folder, MANAGED_DEPTH))
        .filter(wanted)
        .collect()
}

const PATH_BEGINS: &str = "__OA_PATH__";
const PATH_ENDS: &str = "__OA_END__";

/// The `PATH` in what the shell answered: between the marks, whatever its
/// start-up files write before and after.
fn path_between_marks(text: &str) -> Vec<PathBuf> {
    let between = text
        .rsplit_once(PATH_BEGINS)
        .and_then(|(_, rest)| rest.split_once(PATH_ENDS));
    let Some((path, _)) = between else {
        return Vec::new();
    };
    std::env::split_paths(path)
        .filter(|p| p.is_absolute())
        .collect()
}

/// The `PATH` the trader's login shell sets up. It is the one shell OpenAlgo
/// starts, with fixed text, to read the trader's own start-up files.
async fn login_shell_path(errand: &Errand, here: &Surroundings, own: &SearchPath) -> Vec<PathBuf> {
    let shell = here.get("SHELL").map(Path::new);
    let usable = |shell: &&Path| {
        let name = shell.file_name().unwrap_or_default();
        shell.is_absolute() && name != "nologin" && name != "false"
    };
    let Some(shell) = shell.filter(usable).filter(|_| !cfg!(windows)) else {
        return Vec::new();
    };
    let script = format!("printf '{PATH_BEGINS}%s{PATH_ENDS}' \"$PATH\"");
    let command = Command {
        program: vec![shell.into()],
        args: ["-l", "-i", "-c", script.as_str()]
            .map(OsString::from)
            .to_vec(),
    };
    let path = own.joined();
    let environment = |room: &super::Room| {
        let folder = room.folders().map(|f| f.temporary()).unwrap_or_default();
        env::for_program(None, here, &path, &folder, room.mark())
    };
    let limits = short(LOGIN_SHELL_SECONDS, 1024 * 1024);
    match errand.ask(command, environment, limits).await {
        Ok(answered) => path_between_marks(&answered.text),
        Err(_) => Vec::new(),
    }
}

/// The folders to look in, for every engine there is. Starts the trader's
/// shell, so it can take seconds.
pub async fn search_path(
    errand: &Errand,
    specs: &[&'static Spec],
    here: &Surroundings,
) -> SearchPath {
    let around = here.clone();
    let own = tokio::task::spawn_blocking(move || SearchPath::of(around.path(), &around.disks()));
    let own = own.await.unwrap_or_default();
    let shell = login_shell_path(errand, here, &own).await;
    let (specs, here) = (specs.to_vec(), here.clone());
    let all = tokio::task::spawn_blocking(move || {
        let disks = here.disks();
        let engines = specs.iter().flat_map(|s| folders_of(s, &here));
        let shared = SHARED_FOLDERS.iter().filter_map(|t| folder_of(t, &here));
        let system = SYSTEM_FOLDERS.iter().map(PathBuf::from);
        let known = engines
            .chain(shared)
            .chain(managed_folders(&specs, &here, &disks))
            .chain(system)
            .filter(|folder| disks.hold(folder) && folder.is_dir());
        SearchPath::of(own.0.into_iter().chain(shell).chain(known), &disks)
    });
    all.await.unwrap_or_default()
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// The endings of a program's file, in the order they are looked for.
const ENDINGS: &[&str] = match cfg!(windows) {
    true => &[".exe", ".cmd", ".bat", ".com", ""],
    false => &[""],
};

/// Every copy of the engine's program on the path, each real file once.
fn copies(names: &[&str], path: &SearchPath) -> Vec<PathBuf> {
    let (mut found, mut files) = (Vec::new(), Vec::new());
    for name in names {
        for folder in &path.0 {
            let mut named = ENDINGS
                .iter()
                .map(|ending| folder.join(format!("{name}{ending}")));
            let Some(program) = named.find(|p| is_program(p)) else {
                continue;
            };
            let file = real::real(&program).unwrap_or_else(|_| program.clone());
            if !files.contains(&file) {
                files.push(file);
                found.push(program);
            }
        }
    }
    found
}

/// An engine's program as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// The copy, as the page shows it.
    pub path: PathBuf,
    /// What starts it: the real files behind that copy. What an engine is
    /// told apart from another by is about these.
    pub starts: Vec<OsString>,
    pub version: Version,
}

/// What looking for an engine's program gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Ready(Program),
    /// It is older than what OpenAlgo needs.
    TooOld(Program),
    /// There is none.
    Missing,
    /// There is one that cannot be used, or that did not say what it is:
    /// where, and why as the trader reads it.
    Unusable(PathBuf, String),
    /// An administrator's rules keep it away: why. It was not looked for, as
    /// they can hold what runs at every start.
    NotOffered(String),
}

/// What one copy answered.
enum Said {
    Version(Version),
    /// It is no use: why.
    Not(String),
    /// It did not answer in time. Another copy is not asked instead: this is
    /// the one the trader's terminal would start.
    Silent(String),
}

/// What any program of an engine is started with, apart from an answer's own.
pub struct Around<'a> {
    pub errand: &'a Errand,
    pub here: &'a Surroundings,
    pub path: &'a SearchPath,
}

impl Around<'_> {
    /// Ask an engine's program something short, in its own environment.
    pub async fn ask(
        &self,
        spec: &'static Spec,
        starts: &[OsString],
        args: &[&str],
        seconds: u64,
    ) -> Result<super::Answered, super::NotStarted> {
        if let Some(why) = managed::refusal(spec, self.here).await {
            return Err(super::NotStarted(why));
        }
        let command = Command {
            program: starts.to_vec(),
            args: args.iter().map(OsString::from).collect(),
        };
        let path = self.path.joined();
        let environment = |room: &super::Room| {
            let folder = room.folders().map(|f| f.temporary()).unwrap_or_default();
            env::for_program(Some(spec), self.here, &path, &folder, room.mark())
        };
        self.errand
            .ask(command, environment, short(seconds, 64 * 1024))
            .await
    }

    async fn version(&self, spec: &'static Spec, program: &Path, starts: &[OsString]) -> Said {
        let title = spec.title;
        let at = program.display();
        let answered = match self
            .ask(spec, starts, &["--version"], VERSION_SECONDS)
            .await
        {
            Ok(answered) => answered,
            Err(not) => return Said::Not(not.0),
        };
        if answered.ended.why == Why::TooLongInTime {
            return Said::Silent(format!(
                "{title} took longer than {VERSION_SECONDS} seconds to say its version. This \
                 computer may be busy: choose Check again."
            ));
        }
        // Some programs write their banner as an error.
        let text = match answered.text.trim().is_empty() {
            true => answered.ended.errors,
            false => answered.text,
        };
        match (answered.ended.code, (spec.version)(&text)) {
            (Some(0), Some(version)) => Said::Version(version),
            (Some(0), None) if !text.trim().is_empty() => Said::Not(format!(
                "{at} is not {title}: it answered as another program."
            )),
            (Some(guard::NOT_FOUND), _) => Said::Not(format!(
                "{title} at {at} did not start: what it runs on, such as Node.js, was not found. \
                 Check that it starts in a terminal, then choose Check again."
            )),
            (Some(guard::NOT_ALLOWED), _) => Said::Not(format!(
                "OpenAlgo is not allowed to run {title} at {at}. Check the file's permissions, \
                 then choose Check again."
            )),
            _ => Said::Not(format!(
                "{title} at {at} could not say its version. Check that it starts in a terminal, \
                 then choose Check again."
            )),
        }
    }

    /// Look at one copy.
    async fn look_at(&self, spec: &'static Spec, path: &Path) -> Result<Found, Found> {
        let not = |why| Found::Unusable(path.to_path_buf(), why);
        let (file, search, here) = (path.to_path_buf(), self.path.clone(), self.here.clone());
        let starts = tokio::task::spawn_blocking(move || {
            // A link on the path can lead to where the sign-in is.
            let leads_to = real::real(&file).unwrap_or_else(|_| file.clone());
            match not_looked_at(spec, &file, &leads_to, &here) {
                Some(why) => Err(why),
                None => real::starts(&file, &search, &here.disks()),
            }
        });
        let starts = starts.await.unwrap_or_else(|_| Err(UNREAD.into()));
        let starts = starts.map_err(not)?;
        match self.version(spec, path, &starts).await {
            Said::Version(version) => {
                let program = Program {
                    path: path.to_path_buf(),
                    starts,
                    version,
                };
                match version >= spec.oldest {
                    true => Ok(Found::Ready(program)),
                    false => Err(Found::TooOld(program)),
                }
            }
            Said::Silent(why) => Ok(not(why)),
            Said::Not(why) => Err(not(why)),
        }
    }

    /// Find the engine: at the path the trader gave, else on the search path.
    pub async fn find(&self, spec: &'static Spec, by_hand: Option<&Path>) -> Found {
        if let Some(why) = managed::refusal(spec, self.here).await {
            return Found::NotOffered(why);
        }
        let all = match by_hand {
            Some(path) => {
                let (file, here) = (path.to_path_buf(), self.here.clone());
                let refused = tokio::task::spawn_blocking(move || refused_path(spec, &file, &here));
                match refused.await.unwrap_or_else(|_| Some(UNREAD.into())) {
                    Some(why) => return Found::Unusable(path.to_path_buf(), why),
                    None => vec![path.to_path_buf()],
                }
            }
            None => {
                let (names, path) = (spec.names, self.path.clone());
                let looked = tokio::task::spawn_blocking(move || copies(names, &path));
                looked.await.unwrap_or_default()
            }
        };
        let mut best = Found::Missing;
        for copy in all {
            match self.look_at(spec, &copy).await {
                Ok(found) => return found,
                Err(older @ Found::TooOld(_)) if !matches!(best, Found::TooOld(_)) => best = older,
                Err(no) if best == Found::Missing => best = no,
                Err(_) => {}
            }
        }
        best
    }
}

/// Whether the file is called what the engine's program is. Any other name is
/// not even asked for its version, which starts it.
fn has_its_name(spec: &Spec, path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let same = |full: String| match cfg!(any(windows, target_os = "macos")) {
        true => full.eq_ignore_ascii_case(&name),
        false => full == name,
    };
    let with = |name: &'static str| ENDINGS.iter().map(move |ending| format!("{name}{ending}"));
    spec.names.iter().copied().flat_map(with).any(same)
}

/// Why a path the trader gave is not used, decided from the path alone before
/// anything touches the file, then from where it leads and what is there.
/// Blocks.
pub fn refused_path(spec: &Spec, path: &Path, here: &Surroundings) -> Option<String> {
    let (title, at) = (spec.title, path.display());
    let whole = path.is_absolute()
        && path.as_os_str().len() <= LONGEST_PATH
        && !path.as_os_str().as_encoded_bytes().contains(&0)
        && path
            .components()
            .all(|c| c != std::path::Component::ParentDir);
    if !whole {
        return Some(format!(
            "Enter the full path to {title}'s program on this computer."
        ));
    }
    let disks = here.disks();
    if !disks.hold(path) {
        return Some(elsewhere(path));
    }
    if let Some(why) = not_looked_at(spec, path, path, here) {
        return Some(why);
    }
    if !has_its_name(spec, path) {
        let named = spec.names.first().unwrap_or(&spec.kind);
        return Some(format!(
            "This is not a program of {title}'s name. Enter the path to the file named {named}."
        ));
    }
    let Ok(file) = real::real(path) else {
        return Some(format!("No program was found at {at}."));
    };
    if !disks.hold(&file) {
        return Some(elsewhere(path));
    }
    if let Some(why) = not_looked_at(spec, path, &file, here) {
        return Some(why);
    }
    match file.metadata() {
        Ok(found) if found.is_dir() => Some(format!("{at} is a folder, not a program.")),
        Ok(_) if is_program(&file) => None,
        Ok(_) => Some(format!("{at} is not a program.")),
        Err(_) => Some(format!("No program was found at {at}.")),
    }
}

/// Why `file`, which the trader gave as `path`, is not even opened: it is a
/// secret by its name, or lies where the engine keeps its sign-in.
fn not_looked_at(spec: &Spec, path: &Path, file: &Path, here: &Surroundings) -> Option<String> {
    let (title, at) = (spec.title, path.display());
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    if SECRET_NAMES.iter().any(|secret| name.contains(secret)) {
        return Some(format!(
            "{at} is not a program. Enter the path to {title}'s program itself."
        ));
    }
    in_own_folder(spec, file, here).then(|| {
        format!(
            "{at} is inside {title}'s own settings folder, which OpenAlgo never looks into. \
             Enter the path to {title}'s program itself."
        )
    })
}

/// Whether the path is in the engine's settings folder and not where its
/// vendor installs the program.
fn in_own_folder(spec: &Spec, path: &Path, here: &Surroundings) -> bool {
    if folders_of(spec, here).iter().any(|f| within(path, f)) {
        return false;
    }
    let home = here.home();
    let named = spec.home_env.and_then(|name| here.get(name));
    let in_home = spec
        .own_folders
        .iter()
        .filter_map(|name| Some(home.as_ref()?.join(name)));
    in_home
        .chain(named.map(PathBuf::from))
        .any(|own| within(path, &own))
}

/// Whether a path is in a folder, however both are written: with a link on
/// the way, or in other letters where the system takes no notice of them.
fn within(path: &Path, folder: &Path) -> bool {
    let same = |a: &Path, b: &Path| match cfg!(any(windows, target_os = "macos")) {
        true => a
            .to_string_lossy()
            .to_lowercase()
            .eq(&b.to_string_lossy().to_lowercase()),
        false => a == b,
    };
    let folders = [Some(folder.to_path_buf()), real::real(folder).ok()];
    let folders: Vec<PathBuf> = folders.into_iter().flatten().collect();
    path.ancestors()
        .any(|above| folders.iter().any(|folder| same(above, folder)))
}

#[cfg(test)]
mod tests;
