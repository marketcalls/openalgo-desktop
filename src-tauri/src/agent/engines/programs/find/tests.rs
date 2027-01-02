use super::*;
use crate::agent::engines::programs::folder::Root;
use crate::agent::engines::programs::tests::{built, surroundings, Fake, SPEC};
use serde_json::json;
use std::ffi::OsStr;

const ANSWER: &str = "2.1.5 (Fake Engine)";

fn says(version: &str) -> serde_json::Value {
    json!({"--version": [{"say": version}], "*": [{"exit": 9}]})
}

struct Bench {
    programs: Programs,
    home: tempfile::TempDir,
}

fn bench() -> Bench {
    let home = tempfile::tempdir().unwrap();
    let root = Root::under(home.path().join("engines"), Path::new("/data"));
    Bench {
        programs: Programs::new(built("openalgo-desktop"), Some(root)),
        home,
    }
}

impl Bench {
    fn here(&self, more: &[(&str, &OsStr)]) -> Surroundings {
        let home = self.home.path().as_os_str();
        let mut all = vec![("HOME", home), ("USERPROFILE", home)];
        all.extend(more);
        surroundings(&all)
    }

    async fn find(&self, folders: &[&Path], by_hand: Option<&Path>) -> Found {
        let path = SearchPath(folders.iter().map(|f| f.to_path_buf()).collect());
        let here = self.here(&[]);
        let around = Around {
            programs: &self.programs,
            here: &here,
            path: &path,
        };
        around.find(&SPEC, by_hand).await
    }
}

fn why(found: Found) -> String {
    match found {
        Found::Unusable(_, why) => why,
        other => panic!("not unusable but {other:?}"),
    }
}

#[tokio::test]
async fn the_first_copy_that_is_the_engine_and_new_enough_is_it() {
    let bench = bench();
    let other = Fake::new("fake-cli", says("something else 9.9.9"));
    let old = Fake::new("fake-cli", says("2.0.9 (Fake Engine)"));
    let good = Fake::new("fake-cli", says(ANSWER));
    let folders = [&other, &old, &good].map(|f| f.folder.path());
    let program = Program {
        path: good.path.clone(),
        starts: vec![good.path.clone().into()],
        version: Version(2, 1, 5),
    };
    assert_eq!(bench.find(&folders, None).await, Found::Ready(program));
    // Without it the old one is told of, not the stranger before it.
    match bench.find(&folders[..2], None).await {
        Found::TooOld(program) => assert_eq!(program.path, old.path),
        other => panic!("{other:?}"),
    }
    let stranger = why(bench.find(&folders[..1], None).await);
    assert!(
        stranger.contains("answered as another program"),
        "{stranger}"
    );
    assert_eq!(bench.find(&[], None).await, Found::Missing);
}

/// A path by hand is the only one looked at.
#[tokio::test]
async fn a_path_by_hand_is_taken_or_refused_in_plain_words() {
    let bench = bench();
    let good = Fake::new("another-name", says(ANSWER));
    let on_path = Fake::new("fake-cli", says(ANSWER));
    let folders = [on_path.folder.path()];
    match bench.find(&folders, Some(&good.path)).await {
        Found::Ready(program) => assert_eq!(program.path, good.path),
        other => panic!("{other:?}"),
    }
    let missing = good.folder.path().join("gone");
    let cases: [(&Path, &str); 4] = [
        (Path::new("fake-cli"), "full path"),
        (good.folder.path(), "is a folder"),
        (&missing, "No program was found"),
        (&good.folder.path().join("..").join("x"), "full path"),
    ];
    for (path, says) in cases {
        let why = why(bench.find(&folders, Some(path)).await);
        assert!(why.contains(says), "{why}");
    }
}

/// Decided from the path alone: these files are there, and are not touched.
#[test]
fn nothing_in_an_engines_own_folder_is_a_program() {
    let bench = bench();
    let home = bench.home.path();
    let own = home.join(".fake");
    std::fs::create_dir_all(own.join("bin")).unwrap();
    let elsewhere = home.join("moved");
    let here = bench.here(&[("FAKE_HOME", elsewhere.as_os_str())]);
    for path in [
        own.join("sessions"),
        elsewhere.join("x"),
        own.join("a").join("b"),
    ] {
        let why = refused_path(&SPEC, &path, &here).unwrap();
        assert!(why.contains("never looks into"), "{why}");
    }
    for name in ["auth.json", ".credentials.json", "my-token", ".env"] {
        let why = refused_path(&SPEC, &home.join(name), &here).unwrap();
        assert!(why.contains("is not a program"), "{why}");
    }
    // Where its vendor installs the program is no settings folder.
    #[cfg(unix)]
    {
        let why = refused_path(&SPEC, &own.join("bin").join("fake-cli"), &here).unwrap();
        assert!(why.contains("No program was found"), "{why}");
    }
}

#[test]
fn the_shells_path_is_read_between_its_marks() {
    let text =
        format!("Welcome!\n{PATH_BEGINS}no{PATH_ENDS}\n{PATH_BEGINS}/a b:/c:rel{PATH_ENDS}% ");
    let expected: Vec<PathBuf> = std::env::split_paths("/a b:/c:rel")
        .filter(|p| p.is_absolute())
        .collect();
    assert_eq!(path_between_marks(&text), expected);
    for bad in [
        "",
        "/a:/b",
        PATH_BEGINS,
        &format!("{PATH_ENDS}{PATH_BEGINS}/a"),
    ] {
        assert!(path_between_marks(bad).is_empty(), "{bad}");
    }
}

/// An app started from the Dock has a short `PATH`; the folders the trader's
/// shell adds come after it, then those where programs are installed.
#[cfg(unix)]
#[tokio::test]
async fn the_search_path_has_the_shells_folders_and_the_known_ones() {
    use std::os::unix::fs::PermissionsExt;
    let bench = bench();
    let home = bench.home.path();
    let engine = home.join(".fake").join("bin");
    let nvm = |v: &str| home.join(".nvm/versions/node").join(v).join("bin");
    for folder in [&engine, &nvm("v9.1.0"), &nvm("v20.3.1")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    // A shell that answers as one does, with its own words around.
    let shell = home.join("sh");
    std::fs::write(
        &shell,
        "#!/bin/sh\n[ \"$1 $2 $3\" = '-l -i -c' ] || exit 1\necho hello\nPATH=/from/shell:$PATH\n\
         eval \"$4\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let here = bench.here(&[
        ("SHELL", shell.as_os_str()),
        ("PATH", OsStr::new("/usr/bin:/bin:not/whole")),
    ]);
    let SearchPath(found) = search_path(&bench.programs, &[&SPEC], &here).await;
    let expected = [
        "/usr/bin".into(),
        "/bin".into(),
        "/from/shell".into(),
        engine,
        nvm("v20.3.1"),
        nvm("v9.1.0"),
    ];
    assert_eq!(found[..expected.len()], expected);
    // A shell that hangs costs its five seconds and no more.
    std::fs::write(&shell, "#!/bin/sh\nexec sleep 600\n").unwrap();
    let began = std::time::Instant::now();
    let SearchPath(found) = search_path(&bench.programs, &[&SPEC], &here).await;
    assert!(!found.contains(&PathBuf::from("/from/shell")));
    assert!(began.elapsed().as_secs() < 30);
}
