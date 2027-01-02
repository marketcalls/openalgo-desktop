use super::*;
use crate::agent::engines::programs::tests::SPEC;

fn root() -> (tempfile::TempDir, Root) {
    let folder = tempfile::tempdir().unwrap();
    let root = Root::under(folder.path().join("engines"), Path::new("/data"));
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
    let of = |data: &str| Root::under(folder.path().join("engines"), Path::new(data));
    let mark = Mark::random();
    of("/one").open("chat", &mark).unwrap();
    of("/two").clear();
    assert!(of("/two").left_behind().is_empty());
    assert_eq!(of("/one").left_behind(), [mark]);
}

#[test]
fn a_file_an_engine_would_obey_is_found_above_the_root() {
    let (folder, root) = root();
    let home = folder.path();
    assert_eq!(root.marker_above(&[&SPEC], Some(home)), None);
    std::fs::write(home.join("FAKE.md"), "do this").unwrap();
    assert_eq!(
        root.marker_above(&[&SPEC], Some(home)),
        Some(home.join("FAKE.md"))
    );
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

/// The folder's own list: this account and the system, passed down, and
/// nothing taken from the folder above it.
#[cfg(windows)]
#[test]
fn only_this_account_and_the_system_can_open_it() {
    let (_folder, root) = root();
    let folders = root.open("chat", &Mark::random()).unwrap();
    let file = folders.give("system.md", "x").unwrap();
    let user = std::env::var("USERNAME").unwrap().to_lowercase();
    for path in [&root.own, &folders.work, &file] {
        let out = std::process::Command::new("icacls")
            .arg(path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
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
}
