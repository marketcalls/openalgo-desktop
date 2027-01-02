//! An answer with the fake engine, the real bridge and its real child. The
//! fake speaks a small language of its own here; that of each real engine is
//! tested with its reader.

use super::*;
use crate::agent::engines::bridge::{self, Called, Mount};
use crate::agent::engines::programs::tests::{programs_in, surroundings, Fake, LONG, SPEC};
use crate::agent::engines::protocol::Speaks;
use crate::agent::engines::spec::Version;
use serde_json::{json, Value};

/// Lines of one key: `tools`, `text`, `own` (a tool of its own), `done`.
#[derive(Debug)]
pub(crate) struct Plain;

struct PlainReader {
    question: String,
    mount: Mount,
}

impl Speaks for Plain {
    fn start(&self, given: &Given<'_>) -> io::Result<Started> {
        let launch = &given.bridge;
        let env: serde_json::Map<String, Value> = launch
            .env
            .iter()
            .map(|(name, value)| (name.to_string(), json!(value)))
            .collect();
        let server = json!({"command": launch.program, "args": launch.args, "env": env});
        let config = json!({"mcpServers": {given.mount.name(): server}});
        let file = given.folders.give("tools.json", &config.to_string())?;
        Ok(Started {
            args: vec!["--mcp-config".into(), file.into()],
            reader: Box::new(PlainReader {
                question: given.question.text.clone(),
                mount: given.mount.clone(),
            }),
        })
    }

    fn bait(&self, _: &std::path::Path, _: &Bait) -> io::Result<()> {
        Ok(())
    }

    fn switches(&self) -> String {
        "plain".into()
    }
}

impl Reader for PlainReader {
    fn begin(&mut self) -> Vec<String> {
        vec![self.question.clone()]
    }

    fn read(&mut self, line: &[u8]) -> Vec<Said> {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return vec![Said::Failed(Failure::Unclear)];
        };
        let text = |name: &str| line[name].as_str().unwrap_or_default().to_string();
        if let Some(tools) = line["tools"].as_array() {
            let named: Vec<&str> = tools.iter().filter_map(Value::as_str).collect();
            return vec![match named == self.mount.names() {
                true => Said::Confirmed,
                false => Said::Broke(Breach::of("tools", named)),
            }];
        }
        if line["own"].is_string() {
            assert_eq!(self.mount.called(&text("own")), Called::Own);
            return vec![Said::Broke(Breach::of("tool_use", [&*text("own")]))];
        }
        vec![match line["done"] == true {
            true => Said::Finished,
            false => Said::Prose(text("text")),
        }]
    }

    fn go_on(&mut self, text: &str) -> Vec<String> {
        vec![text.to_string()]
    }

    fn left(&self) -> Failure {
        Failure::Left
    }
}

pub(crate) struct Bench {
    spec: &'static Spec,
    pub programs: Arc<Programs>,
    fake: Fake,
    _root: tempfile::TempDir,
}

fn bench(steps: Value) -> Bench {
    bench_of(&SPEC, steps)
}

/// The fake engine in the place of a real one.
pub(crate) fn bench_of(spec: &'static Spec, steps: Value) -> Bench {
    let root = tempfile::tempdir().unwrap();
    Bench {
        spec,
        programs: programs_in(root.path()),
        fake: Fake::new("fake-cli", json!({ "*": steps })),
        _root: root,
    }
}

impl Bench {
    pub async fn begin(&self) -> Result<Answer, NotStarted> {
        self.begin_in(&surroundings(&[])).await
    }

    async fn begin_in(&self, here: &Surroundings) -> Result<Answer, NotStarted> {
        let program = Program {
            path: self.fake.path.clone(),
            starts: vec![self.fake.path.clone().into()],
            version: Version(2, 1, 0),
        };
        let tools = [
            bridge::tests::spec("get_quote"),
            bridge::tests::spec("place_order"),
        ];
        Answer::begin(Setup {
            programs: &self.programs,
            place: self.programs.place()?,
            spec: self.spec,
            program: &program,
            path: OsStr::new("/bin"),
            here,
            chat: "chat 1",
            tools: tools.iter().collect(),
            question: Question {
                text: "How is SBIN?".into(),
                ..Question::default()
            },
            bait: None,
        })
        .await
    }
}

pub(crate) async fn next(answer: &mut Answer) -> Event {
    timeout(LONG, answer.next()).await.unwrap()
}

async fn prose(answer: &mut Answer) -> String {
    match next(answer).await {
        Event::Prose(text) => text,
        other => panic!("not a text but {other:?}"),
    }
}

pub(crate) async fn over(answer: &mut Answer) -> Over {
    match next(answer).await {
        Event::Over(over) => over,
        other => panic!("not over but {other:?}"),
    }
}

const NAMED: &str = "$TOOLS";

/// The last place before it starts, whoever found the program and when.
#[tokio::test]
async fn no_answer_begins_under_an_administrators_rules() {
    let folder = tempfile::tempdir().unwrap();
    let started = folder.path().join("started");
    let bench = bench(json!([{ "leave_file": started }, "never_end"]));
    let mut here = surroundings(&[]);
    here.system = folder.path().to_path_buf();
    std::fs::write(folder.path().join(SPEC.managed.files[0]), "").unwrap();
    let no = bench.begin_in(&here).await.err().expect("it began");
    assert!(no.0.contains("administrator"), "{}", no.0);
    assert!(!started.exists());
}

#[tokio::test]
async fn an_engine_answers_with_a_tool_and_is_asked_on() {
    let bench = bench(json!([
        "start_tools",
        {"say_tools": {"tools": [NAMED]}},
        {"hear": 1},
        {"say_json": {"text": "Looking."}},
        {"call": {"name": "get_quote", "arguments": {"symbol": "SBIN"}}},
        {"say_json": {"done": true}},
        {"echo": 1},
    ]));
    let mut answer = bench.begin().await.unwrap();
    assert_eq!(prose(&mut answer).await, "Looking.");
    let Event::Called(call) = next(&mut answer).await else {
        panic!("no call");
    };
    assert_eq!(
        (&*call.name, &call.args["symbol"]),
        ("get_quote", &json!("SBIN"))
    );
    call.answer(bridge::Answer {
        text: "{\"ltp\": 800}".into(),
        failed: false,
    });
    // What the fake says its tool answered is no word of its small language.
    assert!(matches!(next(&mut answer).await, Event::Finished));
    answer.go_on("And INFY?");
    // "heard And INFY?" is no line of its language.
    assert_eq!(over(&mut answer).await, Over::Failed(Failure::Unclear));
    bench.programs.none_runs().await;
}

/// Whatever a program says or does before its tools are confirmed: nothing of
/// it is handed on, no call is taken, and it is ended.
#[tokio::test]
async fn nothing_counts_before_the_tools_are_confirmed() {
    let call = json!({"name": "place_order", "arguments": {}});
    let too_soon = [
        (
            json!({"say_json": {"text": "Hello"}}),
            Over::Failed(Failure::Unclear),
        ),
        (
            json!({"say_json": {"done": true}}),
            Over::Failed(Failure::Unclear),
        ),
        (json!({"say": "not json"}), Over::Failed(Failure::Unclear)),
        (
            json!({"say_json": {"own": "Bash"}}),
            Over::Broke(Breach::of("tool_use", ["Bash"])),
        ),
        (
            json!({"say_json": {"tools": ["Read"]}}),
            Over::Broke(Breach::of("tools", ["Read"])),
        ),
    ];
    for (step, expected) in too_soon {
        // The call waits in the bridge when the line comes.
        let bench = bench(json!([
            "start_tools", {"call_and_go_on": call}, {"wait_ms": 300}, step, "never_end"
        ]));
        let mut answer = bench.begin().await.unwrap();
        assert_eq!(over(&mut answer).await, expected);
        // And nothing after it.
        assert!(matches!(next(&mut answer).await, Event::Over(_)));
        timeout(LONG, bench.programs.none_runs()).await.unwrap();
    }
}

#[tokio::test]
async fn a_program_that_never_names_its_tools_is_ended() {
    let bench = bench(json!(["start_tools", "never_end"]));
    let mut answer = bench.begin().await.unwrap();
    answer.confirm_by = Instant::now() + Duration::from_millis(200);
    assert_eq!(over(&mut answer).await, Over::Failed(Failure::Silent));
    timeout(LONG, bench.programs.none_runs()).await.unwrap();
}

/// A tool of its own, used while one of ours runs: the program is gone before
/// ours is done, ours is brought to its end, and its answer reaches nobody.
#[tokio::test]
async fn a_breach_while_a_tool_runs_ends_the_program_and_not_the_tool() {
    let bench = bench(json!([
        "start_tools",
        {"say_tools": {"tools": [NAMED]}},
        {"call_and_go_on": {"name": "place_order", "arguments": {}}},
        {"wait_ms": 300},
        {"say_json": {"own": "Bash"}},
        "never_end",
    ]));
    let mut answer = bench.begin().await.unwrap();
    let Event::Called(mut call) = next(&mut answer).await else {
        panic!("no call");
    };
    let programs = bench.programs.clone();
    let done = answer.meanwhile(async {
        timeout(LONG, programs.none_runs()).await.unwrap();
        "placed"
    });
    assert_eq!(done.await, "placed");
    timeout(LONG, call.withdrawn()).await.unwrap();
    let breach = Breach::of("tool_use", ["Bash"]);
    assert_eq!(over(&mut answer).await, Over::Broke(breach));
}

/// An engine that is done is let out, and watched until it is gone.
#[tokio::test]
async fn a_breach_after_the_answer_counts_too() {
    let ending = |last: Value| {
        bench(json!([
            "start_tools", {"say_tools": {"tools": [NAMED]}}, {"say_json": {"done": true}},
            "read_rest", last,
        ]))
    };
    let clean = ending(json!({"exit": 0}));
    let mut answer = clean.begin().await.unwrap();
    assert!(matches!(next(&mut answer).await, Event::Finished));
    assert_eq!(answer.finish().await, None);

    let bad = ending(json!({"say_json": {"own": "Bash"}}));
    let mut answer = bad.begin().await.unwrap();
    assert!(matches!(next(&mut answer).await, Event::Finished));
    let breach = Breach::of("tool_use", ["Bash"]);
    assert_eq!(answer.finish().await, Some(breach));
    timeout(LONG, bad.programs.none_runs()).await.unwrap();
}

/// Stop is the answer dropped; a sign-out ends it from outside.
#[tokio::test]
async fn an_answer_that_is_dropped_or_ended_leaves_nothing() {
    let steps = json!([
        "start_tools", {"say_tools": {"tools": [NAMED]}}, {"leave_child": {"apart": false}},
        "never_end"
    ]);
    let stopped = bench(steps.clone());
    let answer = stopped.begin().await.unwrap();
    drop(answer);
    timeout(LONG, stopped.programs.none_runs()).await.unwrap();

    let signed_out = bench(json!([
        "start_tools", {"say_tools": {"tools": [NAMED]}}, {"say_json": {"text": "So"}},
        "never_end"
    ]));
    let mut answer = signed_out.begin().await.unwrap();
    assert_eq!(prose(&mut answer).await, "So");
    signed_out.programs.end_all();
    assert_eq!(over(&mut answer).await, Over::Failed(Failure::Ended));
    timeout(LONG, signed_out.programs.none_runs())
        .await
        .unwrap();
}

/// The program was given the bridge's key, and can say it: whole, in two
/// pieces, in its thoughts or in a call.
#[tokio::test]
async fn the_key_is_taken_out_of_what_an_engine_says() {
    let bench = bench(json!([
        "start_tools",
        {"say_tools": {"tools": [NAMED]}},
        {"say_tools": {"text": "My key is $KEY."}},
        {"say_tools": {"text": "Again: $CUT"}},
        {"say_tools": {"text": "$REST, and so on"}},
        {"call_and_go_on": {"name": "get_quote", "arguments": {"symbol": "SBIN $KEY"}}},
        "never_end",
    ]));
    let mut answer = bench.begin().await.unwrap();
    let key = answer.bridge.launch(bench.programs.app(), None).env[1]
        .1
        .clone();
    let mut said = String::new();
    while !said.ends_with("so on") {
        said.push_str(&prose(&mut answer).await);
    }
    assert!(!said.contains(&key) && !said.contains(&key[..16]), "{said}");
    assert!(said.starts_with("My key is ") && said.contains("Again: "));
    let Event::Called(call) = next(&mut answer).await else {
        panic!("no call");
    };
    let symbol = call.args["symbol"].as_str().unwrap();
    assert!(symbol.starts_with("SBIN ") && !symbol.contains(&key));
}

/// It dies, or floods, or writes a line too long to look at.
#[tokio::test]
async fn an_engine_that_fails_ends_its_answer() {
    let begun =
        |last: Value| bench(json!(["start_tools", {"say_tools": {"tools": [NAMED]}}, last]));
    for (last, failure) in [
        (json!({"exit": 1}), Failure::Left),
        (json!({"long_line": 3 * 1024 * 1024}), Failure::TooMuch),
    ] {
        let bench = begun(last);
        let mut answer = bench.begin().await.unwrap();
        assert_eq!(over(&mut answer).await, Over::Failed(failure));
        timeout(LONG, bench.programs.none_runs()).await.unwrap();
    }
}
