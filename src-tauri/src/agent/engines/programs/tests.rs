//! Programs as they are started and ended, with the fake engine
//! (`tests/fake_engine`) under the real guard, on each system as it is there.

use super::env::Surroundings;
use super::*;
use crate::agent::engines::spec::{Spec, Version};
use serde_json::{json, Value};
use std::ffi::OsStr;

/// An engine that exists in tests alone.
pub(crate) static SPEC: Spec = Spec {
    kind: "fake",
    title: "Fake Engine",
    names: &["fake-cli"],
    folders_unix: &["~/.fake/bin"],
    folders_windows: &["%APPDATA%/fake"],
    version: |text| Version::read(text.strip_suffix("(Fake Engine)\n")?),
    oldest: Version(2, 1, 0),
    home_env: Some("FAKE_HOME"),
    keeps_out: &["FAKE_API_KEY", "ALL_PROXY"],
    switches: &[("FAKE_NO_UPDATES", "1")],
    markers: &["FAKE.md"],
    own_folders: &[".fake"],
};

/// Long enough for a fresh program's first start on a busy Mac.
pub(crate) const LONG: Duration = Duration::from_secs(60);

/// A program of this crate as the test build made it.
pub(crate) fn built(name: &str) -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let folder = test.parent().and_then(Path::parent).unwrap();
    let program = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        program.is_file(),
        "{} is not built: run the tests with --all-targets",
        program.display()
    );
    warm(&program);
    program
}

/// macOS looks at a fresh program the first time it runs, for seconds on a
/// busy machine. The limits under test are for programs the trader has used.
fn warm(program: &Path) {
    static WARM: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());
    let mut warm = WARM.lock();
    if !warm.iter().any(|p| p == program) {
        // Neither does anything without a plan or an app.
        let _ = std::process::Command::new(program)
            .arg(guard::COMMAND)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        warm.push(program.to_path_buf());
    }
}

/// The fake engine under a name of a test's choice, in a folder of its own.
pub(crate) struct Fake {
    pub folder: tempfile::TempDir,
    pub path: PathBuf,
}

impl Fake {
    pub fn new(name: &str, plan: Value) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let fake = Self {
            path: folder.path().join(file),
            folder,
        };
        let program = built("fake-engine");
        #[cfg(unix)]
        std::os::unix::fs::symlink(program, &fake.path).unwrap();
        #[cfg(windows)]
        std::fs::copy(program, &fake.path).map(drop).unwrap();
        fake.will(plan);
        fake
    }

    /// What it does from now on.
    pub fn will(&self, plan: Value) {
        let mut file = self.path.clone().into_os_string();
        file.push(".plan");
        std::fs::write(file, plan.to_string()).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        Command {
            program: vec![self.path.clone().into()],
            args: args.iter().map(OsString::from).collect(),
        }
    }
}

/// The variables Windows programs cannot start without.
pub(crate) fn surroundings(more: &[(&str, &OsStr)]) -> Surroundings {
    let needed: Vec<(&str, OsString)> = ["SystemRoot", "SystemDrive", "PATHEXT"]
        .into_iter()
        .filter_map(|name| Some((name, std::env::var_os(name)?)))
        .collect();
    let mut all: Vec<(&str, &OsStr)> = needed.iter().map(|(n, v)| (*n, v.as_os_str())).collect();
    all.extend(more);
    Surroundings::of(&all)
}

/// Programs with a root of their own.
struct Bench {
    programs: Programs,
    root: tempfile::TempDir,
}

fn bench() -> Bench {
    let root = tempfile::tempdir().unwrap();
    let shared = root.path().join("engines");
    Bench {
        programs: Programs::new(
            built("openalgo-desktop"),
            Some(Root::under(shared, Path::new("/data"))),
        ),
        root,
    }
}

const ANY: Limits = Limits {
    time: LONG,
    output: Bounds {
        line: 1 << 20,
        all: 1 << 22,
    },
};

impl Bench {
    async fn start(&self, fake: &Fake, limits: Limits) -> Running {
        self.start_with(fake, &[], limits).await
    }

    async fn start_with(&self, fake: &Fake, args: &[&str], limits: Limits) -> Running {
        let room = self.programs.room(Some("chat 1".into())).await.unwrap();
        let folder = room.folders().unwrap().temporary();
        let here = surroundings(&[]);
        let given = env::for_program(Some(&SPEC), &here, OsStr::new("/bin"), &folder, room.mark());
        let place = self.programs.place().unwrap();
        self.programs
            .start(place, room, &fake.command(args), given, limits)
            .unwrap()
    }

    /// The folders that are there now.
    fn folders(&self) -> usize {
        let mut count = 0;
        for app in std::fs::read_dir(self.root.path().join("engines")).unwrap() {
            count += std::fs::read_dir(app.unwrap().path()).unwrap().count();
        }
        count
    }
}

async fn line(running: &mut Running) -> String {
    match tokio::time::timeout(LONG, running.next()).await.unwrap() {
        Some(Did::Wrote(line)) => String::from_utf8(line).unwrap(),
        other => panic!("no line but {other:?}"),
    }
}

async fn end_of(running: &mut Running) -> Ended {
    loop {
        match tokio::time::timeout(LONG, running.next()).await.unwrap() {
            Some(Did::Ended(ended)) => return ended,
            Some(_) => {}
            None => panic!("it ended without a word"),
        }
    }
}

/// The number in "child 41".
fn number(line: &str) -> u32 {
    line.rsplit(' ').next().unwrap().parse().unwrap()
}

pub(crate) fn runs(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessStatus, ProcessesToUpdate, System};
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    system
        .process(pid)
        .is_some_and(|p| !matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead))
}

async fn gone(pid: u32) {
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    while runs(pid) {
        assert!(tokio::time::Instant::now() < until, "{pid} still runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_program_runs_to_its_end_and_leaves_no_folder() {
    let bench = bench();
    let fake = Fake::new(
        "fake-cli",
        json!({"*": [{"say": "one"}, {"complain": "an error"}, {"say": "two"}, {"exit": 3}]}),
    );
    let mut running = bench.start(&fake, ANY).await;
    assert_eq!(line(&mut running).await, "one");
    assert_eq!(line(&mut running).await, "two");
    let ended = end_of(&mut running).await;
    assert_eq!((ended.why, ended.code), (Why::Itself, Some(3)));
    assert_eq!(ended.errors.trim(), "an error");
    assert_eq!(running.next().await, None);
    assert_eq!(bench.folders(), 0);
}

/// The arguments arrive as they were given, whatever a shell would make of
/// them, in an empty folder, and of this process's environment only what is
/// on the list: no key, no library path, no folder of an AppImage.
#[tokio::test]
async fn a_program_gets_what_it_is_given_and_nothing_else() {
    let bench = bench();
    let fake = Fake::new("fake-cli", json!({"*": ["tell"]}));
    let mounted = std::env::temp_dir().join("mounted");
    let inside = mounted.join("usr").join("bin");
    let outside = fake.folder.path().to_path_buf();
    let path = std::env::join_paths([&inside, &outside]).unwrap();
    let secret = OsStr::new("a secret");
    let here = surroundings(&[
        ("HOME", outside.as_os_str()),
        ("PATH", &path),
        ("LC_ALL", OsStr::new("en_IN")),
        ("FAKE_HOME", OsStr::new("kept")),
        ("APPIMAGE", OsStr::new("/home/x/OpenAlgo.AppImage")),
        ("APPDIR", mounted.as_os_str()),
        ("LD_LIBRARY_PATH", inside.as_os_str()),
        ("FAKE_API_KEY", secret),
        ("ALL_PROXY", secret),
        ("OPENALGO_MCP_TOKEN", secret),
        ("AWS_SECRET_ACCESS_KEY", secret),
    ]);
    let room = bench.programs.room(None).await.unwrap();
    let (mark, work) = (room.mark().clone(), room.folders().unwrap().work.clone());
    let temporary = room.folders().unwrap().temporary();
    let search = std::env::join_paths(here.path()).unwrap();
    let given = env::for_program(Some(&SPEC), &here, &search, &temporary, &mark);
    let args = ["-p", "a \"b\" $HOME %PATH% `x`; exit 1 & dir", "", "\\"];
    let mut running = bench
        .programs
        .start(
            bench.programs.place().unwrap(),
            room,
            &fake.command(&args),
            given,
            ANY,
        )
        .unwrap();
    let told: Value = serde_json::from_str(&line(&mut running).await).unwrap();
    assert_eq!(end_of(&mut running).await.code, Some(0));
    assert_eq!(told["args"], json!(args));
    assert_eq!(told["files"], 0);
    let cwd = PathBuf::from(told["cwd"].as_str().unwrap());
    assert_eq!(cwd.file_name(), work.file_name());
    let env = told["env"].as_object().unwrap();
    let of = |name: &str| env.get(name).and_then(Value::as_str).unwrap_or_default();
    assert_eq!(of("PATH"), outside.to_str().unwrap());
    assert_eq!(of("TMPDIR"), temporary.to_str().unwrap());
    assert_eq!(of("HOME"), outside.to_str().unwrap());
    assert_eq!(of("LC_ALL"), "en_IN");
    assert_eq!(of("FAKE_HOME"), "kept");
    assert_eq!(of("FAKE_NO_UPDATES"), "1");
    assert_eq!(of(mark::ENV), mark.as_str());
    assert!(!told.to_string().contains("a secret"), "{env:?}");
    let allowed = [
        "HOME",
        "PATH",
        "LC_ALL",
        "FAKE_HOME",
        "FAKE_NO_UPDATES",
        "TMPDIR",
        "TEMP",
        "TMP",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "PATHEXT",
        mark::ENV,
        // Set by macOS itself in every program.
        "__CF_USER_TEXT_ENCODING",
    ];
    for name in env.keys() {
        let name = name.to_uppercase();
        assert!(allowed.contains(&name.as_str()), "{name} was handed on");
    }
}

#[tokio::test]
async fn a_program_is_written_to_until_nothing_more_comes() {
    let bench = bench();
    let fake = Fake::new("fake-cli", json!({"*": [{"echo": 2}, "read_to_end"]}));
    let mut running = bench.start(&fake, ANY).await;
    running.tell("a").unwrap();
    running.tell("b").unwrap();
    assert_eq!(line(&mut running).await, "heard a");
    assert_eq!(line(&mut running).await, "heard b");
    running.no_more();
    assert_eq!(running.tell("c"), Err(NotTaken));
    assert_eq!(line(&mut running).await, "end after 0");
    assert_eq!(end_of(&mut running).await.why, Why::Itself);
}

/// A program that takes no notice of being asked to end, with a child that
/// does not either and one in a session of its own.
const STUBBORN: &str = r#"{"*": ["deaf", {"leave_child": {}}, {"leave_child": {"apart": true}},
    {"say": "ready"}, "never_end"]}"#;

fn stubborn() -> Fake {
    Fake::new("fake-cli", serde_json::from_str(STUBBORN).unwrap())
}

/// Start the stubborn one and read its children's numbers.
async fn start_stubborn(bench: &Bench, fake: &Fake) -> (Running, [u32; 2]) {
    let mut running = bench.start(fake, ANY).await;
    let near = number(&line(&mut running).await);
    let apart = number(&line(&mut running).await);
    assert_eq!(line(&mut running).await, "ready");
    assert!(runs(near) && runs(apart));
    (running, [near, apart])
}

#[tokio::test]
async fn ending_a_program_ends_everything_it_started() {
    let (bench, fake) = (bench(), stubborn());
    let (running, children) = start_stubborn(&bench, &fake).await;
    let ended = tokio::time::timeout(LONG, running.end()).await.unwrap();
    assert_eq!(ended.unwrap().why, Why::Stopped);
    // Once it says it is over, it is.
    assert!(!runs(children[0]) || cfg!(windows));
    for child in children {
        gone(child).await;
    }
    assert_eq!(bench.folders(), 0);
}

#[tokio::test]
async fn a_program_nobody_holds_any_more_is_ended() {
    let (bench, fake) = (bench(), stubborn());
    let (running, children) = start_stubborn(&bench, &fake).await;
    drop(running);
    bench.programs.none_runs().await;
    for child in children {
        gone(child).await;
    }
    assert_eq!(bench.folders(), 0);
}

#[tokio::test]
async fn sign_out_and_quit_end_every_program() {
    let bench = bench();
    let (one, two) = (stubborn(), stubborn());
    let (mut first, mut children) = start_stubborn(&bench, &one).await;
    let room = bench.programs.room(Some("chat 2".into())).await.unwrap();
    let folder = room.folders().unwrap().temporary();
    let given = env::for_program(
        None,
        &surroundings(&[]),
        OsStr::new(""),
        &folder,
        room.mark(),
    );
    let place = bench.programs.place().unwrap();
    // Both places are taken, and the third says so.
    assert_eq!(
        bench.programs.place().err(),
        Some(NotStarted(ALL_BUSY.into()))
    );
    let mut second = bench
        .programs
        .start(place, room, &two.command(&[]), given, ANY)
        .unwrap();
    children[0] = number(&line(&mut second).await);
    bench.programs.end_all();
    tokio::time::timeout(LONG, bench.programs.none_runs())
        .await
        .unwrap();
    assert_eq!(end_of(&mut first).await.why, Why::Stopped);
    assert_eq!(end_of(&mut second).await.why, Why::Stopped);
    for child in children {
        gone(child).await;
    }
    // What starts after is not ended by it.
    let fake = Fake::new("fake-cli", json!({"*": [{"say": "after"}]}));
    let mut after = bench.start(&fake, ANY).await;
    assert_eq!(line(&mut after).await, "after");
    assert_eq!(end_of(&mut after).await.why, Why::Itself);
}

/// A program that ends leaves nothing behind either, also when what it left
/// holds its output open.
#[tokio::test]
async fn what_a_program_leaves_running_is_ended() {
    let bench = bench();
    let fake = Fake::new(
        "fake-cli",
        json!({"*": [{"leave_child": {"holding": true}}, {"leave_child": {"apart": true}}]}),
    );
    let mut running = bench.start(&fake, ANY).await;
    let near = number(&line(&mut running).await);
    let apart = number(&line(&mut running).await);
    let ended = end_of(&mut running).await;
    assert_eq!((ended.why, ended.code), (Why::Itself, Some(0)));
    gone(near).await;
    gone(apart).await;
    assert_eq!(bench.folders(), 0);
}

#[tokio::test]
async fn a_program_is_cut_off_in_time_and_in_output() {
    let bench = bench();
    let stays = Fake::new("fake-cli", json!({"*": ["never_end"]}));
    let brief = Limits {
        time: Duration::from_secs(1),
        ..ANY
    };
    let mut running = bench.start(&stays, brief).await;
    assert_eq!(end_of(&mut running).await.why, Why::TooLongInTime);

    let floods = Fake::new("fake-cli", json!({"*": [{"flood": 5000}]}));
    let little = Limits {
        output: Bounds {
            line: 6000,
            all: 50_000,
        },
        ..ANY
    };
    let mut running = bench.start(&floods, little).await;
    let (mut lines, mut ended) = (0, None);
    while let Some(did) = running.next().await {
        match did {
            Did::Wrote(_) => lines += 1,
            Did::Ended(e) => ended = Some(e.why),
            Did::WroteTooLong => panic!("no line is too long"),
        }
    }
    assert_eq!(ended, Some(Why::TooMuchOutput));
    assert!(lines <= 10, "{lines}");

    let long = Fake::new(
        "fake-cli",
        json!({"*": [{"long_line": 7000}, {"say": "next"}]}),
    );
    let mut running = bench.start(&long, little).await;
    assert_eq!(running.next().await, Some(Did::WroteTooLong));
    assert_eq!(line(&mut running).await, "next");
    end_of(&mut running).await;
}

/// The app is gone without a word: a crash, a forced quit. Nobody is left to
/// end the program, and it ends all the same.
#[tokio::test]
async fn a_crash_of_the_app_ends_its_programs() {
    let engine = stubborn();
    let app = Fake::new(
        "the-app",
        json!({"*": [{"be_the_app": {
            "guard": built("openalgo-desktop"), "program": engine.path,
        }}]}),
    );
    let here = surroundings(&[]);
    let folder = app.folder.path();
    let mark = Mark::random();
    let mut stand_in = tokio::process::Command::new(&app.path)
        .env_clear()
        .envs(env::for_program(None, &here, OsStr::new(""), folder, &mark))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let out = stand_in.stdout.take().unwrap();
    let mut lines = lines::Lines::new(out, ANY.output);
    let mut next = async || match tokio::time::timeout(LONG, lines.next()).await.unwrap() {
        lines::Read::Line(line) => String::from_utf8(line).unwrap(),
        other => panic!("no line but {other:?}"),
    };
    let mut started = Vec::new();
    for _ in 0..3 {
        started.push(number(&next().await));
    }
    assert_eq!(next().await, "ready");
    assert!(started.iter().all(|pid| runs(*pid)));
    stand_in.kill().await.unwrap();
    for pid in started {
        gone(pid).await;
    }
}

/// A computer that went down with the app, or a guard that was killed with
/// it: the next start finds what still runs by its mark, and nothing else.
#[tokio::test]
async fn the_next_start_ends_what_a_crash_left() {
    let folder = tempfile::tempdir().unwrap();
    let root = Root::under(folder.path().join("engines"), Path::new("/data"));
    let (left, other) = (Mark::random(), Mark::random());
    let folders = root.open("chat 1", &left).unwrap();
    let stay = |mark: &Mark| {
        std::process::Command::new(built("fake-engine"))
            .arg("--only-stay")
            .env(mark::ENV, mark.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut ours, mut theirs) = (stay(&left), stay(&other));
    let programs = Programs::new(built("openalgo-desktop"), Some(root));
    // The first folder of this start is made after that.
    let room = programs.room(Some("chat 1".into())).await.unwrap();
    // Windows ends them with the app: there is nothing to find.
    if cfg!(unix) {
        gone(ours.id()).await;
    }
    assert!(runs(theirs.id()));
    for child in [&mut ours, &mut theirs] {
        let _ = child.kill();
        child.wait().unwrap();
    }
    assert!(!folders.given.exists());
    assert!(room.folders().unwrap().work.exists());
    programs.tidy().await;
    assert!(room.folders().unwrap().work.exists());
}

#[tokio::test]
async fn what_a_shell_would_read_is_never_started() {
    let bench = bench();
    let full = std::env::temp_dir();
    let long = "x".repeat(LONGEST_COMMAND);
    for (program, arg) in [
        (PathBuf::from("engine"), "x"),
        (full.join("engine.cmd"), "x"),
        (full.join("engine.BAT"), "x"),
        (full.join("engine"), long.as_str()),
    ] {
        let room = bench.programs.room(None).await.unwrap();
        let command = Command {
            program: vec![program.into()],
            args: vec![arg.into()],
        };
        let place = bench.programs.place().unwrap();
        assert!(bench
            .programs
            .start(place, room, &command, Vec::new(), ANY)
            .is_err());
    }
    assert_eq!(bench.folders(), 0);
}

#[tokio::test]
async fn a_program_that_is_not_there_says_so_by_its_code() {
    let bench = bench();
    let fake = Fake::new("fake-cli", json!({}));
    std::fs::remove_file(&fake.path).unwrap();
    let mut running = bench.start(&fake, ANY).await;
    let ended = end_of(&mut running).await;
    assert_eq!(
        (ended.why, ended.code),
        (Why::Itself, Some(guard::NOT_FOUND))
    );
}

#[tokio::test]
async fn an_app_that_was_replaced_says_what_to_do() {
    let root = tempfile::tempdir().unwrap();
    let programs = Programs::new(
        root.path().join("gone"),
        Some(Root::under(root.path().join("engines"), Path::new("/data"))),
    );
    let fake = Fake::new("fake-cli", json!({}));
    let room = programs.room(None).await.unwrap();
    let place = programs.place().unwrap();
    let no = programs.start(place, room, &fake.command(&[]), Vec::new(), ANY);
    assert_eq!(no.err(), Some(NotStarted(APP_REPLACED.into())));
}
