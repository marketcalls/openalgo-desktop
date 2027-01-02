use super::*;
use crate::agent::engines::programs::tests::{programs_in, surroundings, Fake, SPEC};
use crate::agent::engines::programs::Programs;
use serde_json::json;
use std::ffi::OsStr;
use std::sync::Arc;

const ANSWER: &str = "2.1.5 (Fake Engine)";

fn says(version: &str) -> serde_json::Value {
    json!({"--version": [{"say": version}], "*": [{"exit": 9}]})
}

struct Bench {
    programs: Arc<Programs>,
    home: tempfile::TempDir,
}

fn bench() -> Bench {
    let home = tempfile::tempdir().unwrap();
    Bench {
        programs: programs_in(home.path()),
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
        self.find_in(&self.here(&[]), folders, by_hand).await
    }

    async fn find_in(
        &self,
        here: &Surroundings,
        folders: &[&Path],
        by_hand: Option<&Path>,
    ) -> Found {
        let path = SearchPath(folders.iter().map(|f| f.to_path_buf()).collect());
        let around = Around {
            errand: &self.programs.errand(),
            here,
            path: &path,
        };
        around.find(&SPEC, by_hand).await
    }
}

/// The engine, leaving a file where it was started.
struct Watched {
    fake: Fake,
    started: PathBuf,
}

impl Watched {
    fn new(name: &str) -> Self {
        let fake = Fake::new(name, json!([]));
        let started = fake.folder.path().join("started");
        let leaves = json!({"leave_file": started});
        fake.will(json!({"*": [leaves, {"say": ANSWER}]}));
        Self { fake, started }
    }

    fn was_started(&self) -> bool {
        self.started.exists()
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
        starts: vec![real::real(&good.path).unwrap().into()],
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
    let good = Fake::new("fake-cli", says(ANSWER));
    let on_path = Fake::new("fake-cli", says(ANSWER));
    let folders = [on_path.folder.path()];
    match bench.find(&folders, Some(&good.path)).await {
        Found::Ready(program) => assert_eq!(program.path, good.path),
        other => panic!("{other:?}"),
    }
    let missing = good.folder.path().join("gone").join("fake-cli");
    let folder = good.folder.path().join("in").join("fake-cli");
    std::fs::create_dir_all(&folder).unwrap();
    let cases: [(&Path, &str); 4] = [
        (Path::new("fake-cli"), "full path"),
        (&folder, "is a folder"),
        (&missing, "No program was found"),
        (&good.folder.path().join("..").join("x"), "full path"),
    ];
    for (path, says) in cases {
        let why = why(bench.find(&folders, Some(path)).await);
        assert!(why.contains(says), "{why}");
    }
}

/// A link to a program is shown by its own name and started by the file it
/// leads to, which is what is asked for its version.
#[cfg(unix)]
#[tokio::test]
async fn the_file_behind_a_link_is_the_program() {
    let bench = bench();
    let good = Fake::new("fake-cli-2.1.5", says(ANSWER));
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("fake-cli");
    std::os::unix::fs::symlink(&good.path, &link).unwrap();
    match bench.find(&[links.path()], None).await {
        Found::Ready(program) => {
            assert_eq!(program.path, link);
            assert_eq!(program.starts, [real::real(&good.path).unwrap()]);
        }
        other => panic!("{other:?}"),
    }
    // One that leads to where the sign-in is, is not opened.
    let own = bench.home.path().join(".fake");
    std::fs::create_dir(&own).unwrap();
    std::fs::rename(&good.path, own.join("x")).unwrap();
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(own.join("x"), &link).unwrap();
    for found in [
        bench.find(&[links.path()], None).await,
        bench.find(&[], Some(&link)).await,
    ] {
        let why = why(found);
        assert!(why.contains("never looks into"), "{why}");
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
    let program = |folder: &Path, name: &str| {
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join(name);
        std::fs::write(&file, "").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    std::fs::create_dir_all(&engine).unwrap();
    let nvm = |v: &str| home.join(".nvm/versions/node").join(v).join("bin");
    program(&nvm("v9.1.0"), "node");
    program(&nvm("v20.3.1"), "node");
    let asdf = |tool: &str| home.join(".asdf/installs").join(tool).join("1.0.0/bin");
    program(&asdf("fake"), "fake-cli");
    program(&asdf("ruby"), "ruby");
    let volta = home.join(".volta/tools/image/packages/@fake/cli/bin");
    program(&volta, "fake-cli");
    // What only chooses between them is not looked in, wherever it is named.
    let shims = home.join(".asdf/shims");
    program(&shims, "fake-cli");
    let chooses = home.join(".volta/bin");
    program(&chooses, "volta-shim");
    let paths = [Path::new("/usr/bin"), &shims, Path::new("/bin"), &chooses];
    let paths = std::env::join_paths(paths.iter().chain(&[Path::new("not/whole")])).unwrap();
    // A shell that answers as one does, with its own words around.
    let shell = home.join("sh");
    std::fs::write(
        &shell,
        "#!/bin/sh\n[ \"$1 $2 $3\" = '-l -i -c' ] || exit 1\necho hello\nPATH=/from/shell:$PATH\n\
         eval \"$4\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let here = bench.here(&[("SHELL", shell.as_os_str()), ("PATH", &paths)]);
    let SearchPath(found) = search_path(&bench.programs.errand(), &[&SPEC], &here).await;
    let expected = [
        "/usr/bin".into(),
        "/bin".into(),
        "/from/shell".into(),
        engine,
        nvm("v20.3.1"),
        nvm("v9.1.0"),
        asdf("fake"),
        volta,
    ];
    assert_eq!(found[..expected.len()], expected);
    assert!(!found.contains(&asdf("ruby")));
    assert!(!found.contains(&shims) && !found.contains(&chooses));
    // A shell that hangs costs its five seconds and no more.
    std::fs::write(&shell, "#!/bin/sh\nexec sleep 600\n").unwrap();
    let began = std::time::Instant::now();
    let SearchPath(found) = search_path(&bench.programs.errand(), &[&SPEC], &here).await;
    assert!(!found.contains(&PathBuf::from("/from/shell")));
    assert!(began.elapsed().as_secs() < 30);
}

/// Only a program of the engine's name is asked for its version, which starts
/// it: no other program of the computer can be named here and run.
#[tokio::test]
async fn a_program_of_another_name_is_not_started() {
    let bench = bench();
    let other = Watched::new("calculator");
    let why = why(bench.find(&[], Some(&other.fake.path)).await);
    assert!(why.starts_with("This is not a program of Fake Engine's name"));
    assert!(!other.was_started());
    let engine = Watched::new("fake-cli");
    let found = bench.find(&[], Some(&engine.fake.path)).await;
    assert!(matches!(found, Found::Ready(_)) && engine.was_started());
}

/// A program on a share would run here with all the trader may do, and only
/// looking at it signs Windows in to the other computer. It is used neither by
/// its path, nor by `PATH`, nor through a link.
#[tokio::test]
async fn nothing_on_another_computers_disk_is_started() {
    let bench = bench();
    let engine = Watched::new("fake-cli");
    let (share, program) = (engine.fake.folder.path(), engine.fake.path.as_path());
    let mut here = bench.here(&[("PATH", share.as_os_str())]);
    here.shares = vec![share.to_path_buf(), real::real(share).unwrap()];
    let errand = bench.programs.errand();
    let SearchPath(folders) = search_path(&errand, &[&SPEC], &here).await;
    assert!(!folders.iter().any(|f| f == share), "{folders:?}");
    let nowhere = share.join("nowhere").join("fake-cli");
    for path in [program, &nowhere] {
        let why = why(bench.find_in(&here, &[], Some(path)).await);
        assert!(why.contains("is not on a disk of this computer"), "{why}");
    }
    #[cfg(unix)]
    {
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("fake-cli");
        std::os::unix::fs::symlink(program, &link).unwrap();
        for found in [
            bench.find_in(&here, &[], Some(&link)).await,
            bench.find_in(&here, &[links.path()], None).await,
        ] {
            let why = why(found);
            assert!(why.contains("is not on a disk of this computer"), "{why}");
        }
    }
    assert!(!engine.was_started());
    // The same program is one where the disk is this computer's.
    let here = bench.here(&[("PATH", share.as_os_str())]);
    let SearchPath(folders) = search_path(&errand, &[&SPEC], &here).await;
    assert!(folders.iter().any(|f| f == share), "{folders:?}");
    let found = bench.find_in(&here, &[], Some(program)).await;
    assert!(matches!(found, Found::Ready(_)), "{found:?}");
}

/// The same file by the name another computer would use for it.
#[cfg(windows)]
#[tokio::test]
async fn a_windows_share_is_refused_by_its_form() {
    let bench = bench();
    let engine = Watched::new("fake-cli");
    let path = engine.fake.path.to_str().unwrap();
    let (drive, rest) = path.split_once(r":\").unwrap();
    for share in [
        format!(r"\\localhost\{drive}$\{rest}"),
        format!(r"\\?\UNC\localhost\{drive}$\{rest}"),
    ] {
        let why = why(bench.find(&[], Some(Path::new(&share))).await);
        assert!(why.contains("is not on a disk of this computer"), "{why}");
    }
    assert!(!engine.was_started());
}

/// An administrator's rules can run a command at every start: the program is
/// not even asked for its version, by whoever looks.
#[tokio::test]
async fn an_engine_with_an_administrators_rules_is_not_started() {
    let bench = bench();
    let engine = Watched::new("fake-cli");
    let program = engine.fake.path.as_path();
    let mut here = bench.here(&[]);
    here.system = bench.home.path().to_path_buf();
    std::fs::write(here.system.join(SPEC.managed.files[0]), "").unwrap();
    for (folders, by_hand) in [
        (vec![engine.fake.folder.path()], None),
        (vec![], Some(program)),
    ] {
        match bench.find_in(&here, &folders, by_hand).await {
            Found::NotOffered(why) => assert!(why.contains("administrator"), "{why}"),
            other => panic!("{other:?}"),
        }
    }
    let around = Around {
        errand: &bench.programs.errand(),
        here: &here,
        path: &SearchPath::default(),
    };
    let asked = around.ask(&SPEC, &[program.into()], &["status"], 8).await;
    assert!(asked.is_err_and(|no| no.0.contains("administrator")));
    assert!(!engine.was_started());
}
