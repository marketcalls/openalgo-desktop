//! What OpenAlgo knows of an engine before it is found: its names, where its
//! vendor installs it, which version will do, and what its programs are told
//! through their environment. Fixed data, one value per engine.

use super::managed::Managed;
use super::protocol::Speaks;
use super::sign_in::Asks;
use std::fmt;

/// A program's version, as far as it is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// `2.1.299` at the start of `text`; what follows a third number is not
    /// looked at.
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text.trim().splitn(3, '.');
        let whole = |part: Option<&str>| part?.parse().ok();
        let (major, minor) = (whole(parts.next())?, whole(parts.next())?);
        let last = parts.next()?;
        let end = last
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(last.len());
        Some(Self(major, minor, last[..end].parse().ok()?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// An engine, as OpenAlgo knows it.
#[derive(Debug)]
pub struct Spec {
    /// Its name in the database, in a model's name and in the page's
    /// addresses.
    pub kind: &'static str,
    /// Its name as the trader reads it.
    pub title: &'static str,
    /// The program's file names, without an extension.
    pub names: &'static [&'static str],
    /// Where its vendor installs it: `~/`, `%APPDATA%/` and `%LOCALAPPDATA%/`
    /// stand for the trader's folders.
    pub folders_unix: &'static [&'static str],
    pub folders_windows: &'static [&'static str],
    /// The version in what `--version` answered; `None` when another program
    /// answered.
    pub version: fn(&str) -> Option<Version>,
    /// The oldest version that understands every switch OpenAlgo sets. An
    /// older one ignores them, and with them what keeps it in.
    pub oldest: Version,
    /// The variable that names the folder of its own settings.
    pub home_env: Option<&'static str>,
    /// Never in its environment, whatever else would put it there: a key
    /// that would bill the trader another way, a switch of a session this
    /// app was itself started from.
    pub keeps_out: &'static [&'static str],
    /// Set for everything it is started for.
    pub switches: &'static [(&'static str, &'static str)],
    /// Files and folders it looks for from its working folder upwards, and
    /// would obey.
    pub markers: &'static [&'static str],
    /// The folders in the trader's home that hold its settings and its
    /// sign-in. OpenAlgo never opens, lists or looks into them.
    pub own_folders: &'static [&'static str],
    /// How it is asked, and read.
    pub speaks: &'static dyn Speaks,
    /// What signs it in, after the program's name, in the trader's terminal.
    pub sign_in: &'static str,
    pub sign_out: &'static str,
    /// How it is asked whether it is signed in.
    pub asks: Asks,
    pub managed: Managed,
    /// What installs it, for the trader to type: OpenAlgo runs no installer.
    pub install: &'static str,
    /// Its maker's page.
    pub about: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_and_compare_as_numbers() {
        assert_eq!(Version::read("2.1.299"), Some(Version(2, 1, 299)));
        assert_eq!(Version::read(" 0.174.0-beta.1"), Some(Version(0, 174, 0)));
        for bad in ["", "2.1", "2.1.x", "v2.1.3", "2.-1.3"] {
            assert_eq!(Version::read(bad), None, "{bad}");
        }
        assert!(Version(2, 1, 99) < Version(2, 1, 299));
        assert!(Version(2, 10, 0) > Version(2, 9, 9));
        assert_eq!(Version(2, 1, 3).to_string(), "2.1.3");
    }
}
