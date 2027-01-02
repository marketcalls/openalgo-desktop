use super::*;
use crate::agent::engines::programs::tests::{root_in, SPECS};

fn root() -> (tempfile::TempDir, Root) {
    let folder = tempfile::tempdir().unwrap();
    let root = root_in(folder.path());
    (folder, root)
}

#[test]
fn a_working_folder_is_the_same_each_time_and_empty() {
    let (_folder, root) = root();
    let first = root.open("chat 7", &Mark::random()).unwrap();
    std::fs::write(first.work.join("left.txt"), "x").unwrap();
    std::fs::create_dir(first.work.join("left")).unwrap();
    let second = root.open("chat 7", &Mark::random()).unwrap();
    assert_eq!(first.work, second.work);
    assert_ne!(first.given, second.given);
    assert_eq!(std::fs::read_dir(&second.work).unwrap().count(), 0);
    assert_ne!(
        root.open("chat 8", &Mark::random()).unwrap().work,
        second.work
    );

    let given = second.give("system.md", "words").unwrap();
    assert_eq!(std::fs::read_to_string(&given).unwrap(), "words");
    // A file is given once: what is there is not written over.
    assert!(second.give("system.md", "others").is_err());
    second.clear();
    assert!(!second.work.exists() && !second.given.exists());
}

#[test]
fn what_an_app_left_is_found_by_its_mark_and_removed() {
    let (_folder, root) = root();
    assert!(root.left_behind().is_empty());
    let mark = Mark::random();
    root.open("chat 1", &mark).unwrap();
    std::fs::create_dir(root.own.join("g-not a mark")).unwrap();
    assert_eq!(root.left_behind(), [mark]);
    root.clear();
    assert!(root.left_behind().is_empty());
    assert_eq!(std::fs::read_dir(&root.own).unwrap().count(), 0);
}

#[test]
fn two_data_folders_have_their_own() {
    let folder = tempfile::tempdir().unwrap();
    let shared = folder.path().join("engines");
    let of = |data: &str| Root::under(shared.clone(), Path::new(data), None, SPECS);
    let mark = Mark::random();
    of("/one").open("chat", &mark).unwrap();
    of("/two").clear();
    assert!(of("/two").left_behind().is_empty());
    assert_eq!(of("/one").left_behind(), [mark]);
}

/// Why nothing would be started, with the root's folders made.
fn refused(root: &Root) -> Option<String> {
    root.open("chat", &Mark::random()).unwrap();
    root.nothing_to_obey().err().map(|NoFolder(why)| why)
}

#[test]
fn a_file_an_engine_would_obey_is_found_above_the_root() {
    let (folder, root) = root();
    assert_eq!(refused(&root), None);
    for place in [folder.path(), &root.shared, &root.own] {
        let file = place.join("FAKE.md");
        std::fs::write(&file, "do this").unwrap();
        let why = refused(&root).unwrap();
        assert!(why.contains("FAKE.md"), "{why}");
        assert!(why.contains(&place.display().to_string()), "{why}");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(refused(&root), None);
    }
}

/// The name is the file system's to compare: where it takes no notice of
/// letter case, an engine that opens `FAKE.md` reads this file.
#[test]
fn a_name_in_other_letters_is_found_where_it_is_the_same_file() {
    let (folder, root) = root();
    std::fs::write(folder.path().join("Fake.MD"), "do this").unwrap();
    let same = folder.path().join("FAKE.md").exists();
    assert_eq!(same, cfg!(any(windows, target_os = "macos")));
    assert_eq!(refused(&root).is_some(), same);
}

/// An engine's own settings folder is in the trader's home and is loaded
/// wherever it runs. Anywhere else a folder of that name is a stranger's.
#[test]
fn an_engines_own_folder_is_passed_over_in_the_home_alone() {
    let (folder, root) = root();
    std::fs::create_dir(folder.path().join(".fake")).unwrap();
    assert_eq!(refused(&root), None);
    let elsewhere = Root {
        home: Some(folder.path().join("home")),
        ..root.clone()
    };
    assert!(refused(&elsewhere).unwrap().contains(".fake"));
    std::fs::create_dir(root.shared.join(".fake")).unwrap();
    assert!(refused(&root).unwrap().contains(".fake"));
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

    fn mode(path: &Path) -> u32 {
        path.symlink_metadata().unwrap().mode() & 0o7777
    }

    #[test]
    fn only_this_account_can_open_any_of_it() {
        let (_folder, root) = root();
        let folders = root.open("chat", &Mark::random()).unwrap();
        for folder in [
            &root.shared,
            &root.own,
            &folders.work,
            &folders.given,
            &folders.temporary(),
        ] {
            assert_eq!(mode(folder), 0o700, "{}", folder.display());
        }
        assert_eq!(mode(&folders.give("x", "").unwrap()), 0o600);
    }

    /// Anybody can make a folder in `/tmp` first: one that is open, or a link
    /// to another, is refused and left as it is.
    #[test]
    fn a_folder_somebody_else_prepared_is_refused() {
        let (_folder, root) = root();
        std::fs::create_dir(&root.shared).unwrap();
        std::fs::set_permissions(&root.shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        let NoFolder(why) = root.open("chat", &Mark::random()).unwrap_err();
        assert!(why.contains(&root.shared.display().to_string()), "{why}");
        assert_eq!(mode(&root.shared), 0o755);
        std::fs::remove_dir(&root.shared).unwrap();

        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::set_permissions(elsewhere.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        symlink(elsewhere.path(), &root.shared).unwrap();
        assert!(root.open("chat", &Mark::random()).is_err());
        assert!(root.left_behind().is_empty());
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    /// The engine sees where it really is, so the folders above that count as
    /// well as those on the path as it is written.
    #[test]
    fn a_file_above_the_real_folder_is_found_too() {
        let (folder, real) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let below = real.path().join("below");
        std::fs::create_dir(&below).unwrap();
        let link = folder.path().join("link");
        symlink(&below, &link).unwrap();
        let root = Root::under(link.join("engines"), Path::new("/data"), None, SPECS);
        assert_eq!(refused(&root), None);
        std::fs::write(real.path().join("FAKE.md"), "do this").unwrap();
        assert!(refused(&root).unwrap().contains("FAKE.md"));
    }

    /// Where the system has a folder for this account alone, no other account
    /// can put a file above an engine after the look for one.
    #[test]
    fn the_folders_are_where_no_other_account_can_write() {
        use std::ffi::OsStr;
        let own = tempfile::tempdir().unwrap();
        let set = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(own.path(), mode).unwrap();
        };
        let named = |path: &Path| {
            let here = Surroundings::of(&[("XDG_RUNTIME_DIR", path.as_os_str())]);
            system::shared(&here).unwrap()
        };
        set(0o700);
        let found = named(own.path());
        let above = found.parent().unwrap();
        if cfg!(target_os = "macos") {
            assert!(system::is_private(above), "{}", above.display());
            return;
        }
        assert_eq!(above, own.path());
        set(0o755);
        for other in [own.path(), Path::new("relative"), Path::new("/")] {
            assert_eq!(named(other).parent(), Some(Path::new("/tmp")));
        }
        let none = Surroundings::of(&[("XDG_RUNTIME_DIR", OsStr::new(""))]);
        let found = system::shared(&none).unwrap();
        assert_eq!(found.parent(), Some(Path::new("/tmp")));
    }

    /// A link an engine left in its folder is removed, not followed.
    #[test]
    fn what_a_link_points_to_is_left_alone() {
        let (_folder, root) = root();
        let kept = tempfile::tempdir().unwrap();
        std::fs::write(kept.path().join("mine"), "x").unwrap();
        let folders = root.open("chat", &Mark::random()).unwrap();
        symlink(kept.path(), folders.work.join("link")).unwrap();
        folders.clear();
        assert!(!folders.work.exists());
        assert!(kept.path().join("mine").exists());
    }
}

#[cfg(windows)]
mod on_windows {
    use super::*;
    use std::process::Command;

    fn run(program: &str, args: &[&str]) -> String {
        let out = Command::new(program).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{program} {args:?}: {text}");
        text
    }

    /// Everybody, whatever the language of this Windows.
    const EVERYONE: &str = "*S-1-1-0:(OI)(CI)F";
    const ADMINISTRATORS: &str = "*S-1-5-32-544";

    /// The folder's own list: this account and the system, passed down, and
    /// nothing taken from the folder above it.
    #[test]
    fn only_this_account_and_the_system_can_open_it() {
        let (_folder, root) = root();
        let folders = root.open("chat", &Mark::random()).unwrap();
        let file = folders.give("system.md", "x").unwrap();
        let user = std::env::var("USERNAME").unwrap().to_lowercase();
        for path in [&root.own, &folders.work, &file] {
            let text = run("icacls", &[path.to_str().unwrap()]).to_lowercase();
            let entries: Vec<&str> = text
                .lines()
                .filter(|line| line.contains(":(") || line.contains(":f"))
                .collect();
            assert_eq!(entries.len(), 2, "{text}");
            assert!(
                entries.iter().any(|e| e.contains(&format!("\\{user}:"))),
                "{text}"
            );
            assert!(entries.iter().any(|e| e.contains("system:")), "{text}");
        }
        for folder in [&root.shared, &root.own, &folders.work, &folders.given] {
            assert!(system::is_private(folder), "{}", folder.display());
        }
    }

    /// A folder somebody else prepared is refused and left as it is, and
    /// nothing in it is read or removed.
    fn a_strangers(root: &Root) {
        let kept = root.own.join("w-kept");
        let mark = format!("{GIVEN}{}", Mark::random().as_str());
        for folder in [&kept, &root.own.join(mark)] {
            std::fs::create_dir_all(folder).unwrap();
        }
        assert!(!system::is_private(&root.shared));
        let NoFolder(why) = root.open("chat", &Mark::random()).unwrap_err();
        assert!(why.contains(&root.shared.display().to_string()), "{why}");
        assert!(root.left_behind().is_empty());
        root.clear();
        assert!(kept.exists());
    }

    #[test]
    fn a_folder_with_the_list_of_the_one_above_is_refused() {
        let (_folder, root) = root();
        std::fs::create_dir(&root.shared).unwrap();
        a_strangers(&root);
    }

    #[test]
    fn a_folder_that_lets_in_another_is_refused() {
        let (_folder, root) = root();
        root.open("chat", &Mark::random()).unwrap();
        assert!(system::is_private(&root.shared));
        run(
            "icacls",
            &[root.shared.to_str().unwrap(), "/grant", EVERYONE],
        );
        a_strangers(&root);
    }

    /// The account that owns a folder can change who is let in at any time.
    #[test]
    fn a_folder_of_another_owner_is_refused() {
        let (_folder, root) = root();
        root.open("chat", &Mark::random()).unwrap();
        run(
            "icacls",
            &[root.shared.to_str().unwrap(), "/setowner", ADMINISTRATORS],
        );
        a_strangers(&root);
    }

    /// The junction's own list is not the one of the folder behind it: it is
    /// refused for being one, with ours behind it.
    #[test]
    fn a_junction_is_refused() {
        let (folder, root) = root();
        let behind = folder.path().join("behind");
        system::private(&behind).unwrap();
        let link = root.shared.to_str().unwrap();
        run(
            "cmd",
            &["/c", "mklink", "/J", link, behind.to_str().unwrap()],
        );
        a_strangers(&root);
    }
}
