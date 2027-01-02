//! The bridge from both ends: what an engine's side of it says, and who else
//! on this computer could knock.

use super::*;
use crate::agent::engines::programs::tests::{bench, built, end_of, line, Fake, LONG};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};
use tokio::net::TcpStream;

pub(crate) fn spec(name: &'static str) -> ToolSpec {
    ToolSpec {
        name,
        description: "What it does.".into(),
        parameters: json!({"type": "object", "properties": {"symbol": {"type": "string"}}}),
        needs_approval: false,
    }
}

pub(crate) async fn open() -> (Bridge, mpsc::Receiver<Asked>) {
    let tools = [spec("get_quote"), spec("place_order")];
    Bridge::open("chat 1", &tools).await.unwrap()
}

/// An engine's end of the child, with the child's own code behind it.
struct Engine {
    to: DuplexStream,
    from: Lines<BufReader<DuplexStream>>,
}

impl Engine {
    fn at(bridge: &Bridge) -> Self {
        let (to, input) = tokio::io::duplex(1 << 16);
        let (output, from) = tokio::io::duplex(1 << 16);
        let launch = bridge.launch(Path::new("/app"), None);
        let of = |name: &str| {
            launch
                .env
                .iter()
                .find(|(n, _)| *n == name)
                .unwrap()
                .1
                .clone()
        };
        let (address, key) = (of(child::ADDRESS_ENV), of(child::KEY_ENV));
        tokio::spawn(async move {
            child::serve(&address, Secret::new(key), input, output).await;
        });
        Self {
            to,
            from: BufReader::new(from).lines(),
        }
    }

    async fn says(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.to.write_all(line.as_bytes()).await.unwrap();
    }

    async fn calls(&mut self, id: u64, tool: &str) {
        self.says(json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": {"symbol": "SBIN"}, "_meta": {"progressToken": id}},
        }))
        .await;
    }

    async fn hears(&mut self) -> Value {
        let line = tokio::time::timeout(LONG, self.from.next_line()).await;
        let line = line.expect("no answer").unwrap().expect("it has ended");
        serde_json::from_str(&line).unwrap()
    }

    /// The text of the answer to a call, and whether it says it failed.
    async fn answer(&mut self, id: u64) -> (String, bool) {
        loop {
            let heard = self.hears().await;
            if heard["id"] == id {
                let result = &heard["result"];
                let text = result["content"][0]["text"].as_str().unwrap();
                return (text.to_string(), result["isError"] == true);
            }
        }
    }
}

async fn taken(calls: &mut mpsc::Receiver<Asked>) -> Asked {
    let asked = tokio::time::timeout(LONG, calls.recv()).await;
    asked.expect("no call came").unwrap()
}

fn says(text: &str) -> Answer {
    Answer {
        text: text.into(),
        failed: false,
    }
}

#[tokio::test]
async fn a_call_comes_out_whole_and_its_answer_goes_back() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    engine
        .says(json!({"id": 1, "method": "initialize", "params": {}}))
        .await;
    assert_eq!(
        engine.hears().await["result"]["serverInfo"]["name"],
        "openalgo"
    );
    engine
        .says(json!({"method": "notifications/initialized"}))
        .await;
    engine.says(json!({"id": 2, "method": "tools/list"})).await;
    let listed = engine.hears().await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[1]["name"], "place_order");
    assert_eq!(tools[1]["description"], "What it does.");
    assert_eq!(tools[1]["inputSchema"]["type"], "object");

    // Two at a time, answered the other way round.
    engine.calls(3, "get_quote").await;
    let first = taken(&mut calls).await;
    engine.calls(4, "place_order").await;
    let second = taken(&mut calls).await;
    assert_eq!((&*first.name, &*second.name), ("get_quote", "place_order"));
    assert_eq!(Value::Object(first.args.clone()), json!({"symbol": "SBIN"}));
    let refused = Answer {
        text: "The trader declined it.".into(),
        failed: true,
    };
    second.answer(refused.clone());
    assert_eq!(engine.answer(4).await, (refused.text, true));
    first.answer(says("800"));
    assert_eq!(engine.answer(3).await, ("800".into(), false));
}

#[tokio::test]
async fn a_call_that_is_withdrawn_is_told_to_the_turn_and_never_answered() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    engine.calls(1, "place_order").await;
    let mut asked = taken(&mut calls).await;
    let waits = tokio::time::timeout(Duration::from_millis(50), asked.withdrawn()).await;
    assert!(waits.is_err(), "nobody had withdrawn it");
    engine
        .says(json!({"method": "notifications/cancelled", "params": {"requestId": 1}}))
        .await;
    tokio::time::timeout(LONG, asked.withdrawn()).await.unwrap();
    asked.answer(says("placed"));
    engine.says(json!({"id": 2, "method": "ping"})).await;
    assert_eq!(engine.hears().await["id"], 2);
}

/// With the turn goes the bridge. A call the turn had taken may have run,
/// and one after it has not.
#[tokio::test]
async fn nothing_is_called_once_the_bridge_is_gone() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    engine.calls(1, "place_order").await;
    let mut asked = taken(&mut calls).await;
    drop(bridge);
    tokio::time::timeout(LONG, asked.withdrawn()).await.unwrap();
    let (text, failed) = engine.answer(1).await;
    assert!(failed && text.contains("may have taken effect"), "{text}");
    engine.calls(2, "place_order").await;
    let (text, failed) = engine.answer(2).await;
    assert!(failed && text.contains("was not run"), "{text}");
}

/// The turn has ended, and its bridge is not closed yet.
#[tokio::test]
async fn a_call_nobody_takes_says_so() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    engine.calls(1, "get_quote").await;
    drop(taken(&mut calls).await);
    assert!(engine
        .answer(1)
        .await
        .0
        .contains("before the tool answered"));
    drop(calls);
    engine.calls(2, "get_quote").await;
    assert!(engine.answer(2).await.0.contains("the tool was not run"));
}

#[tokio::test]
async fn a_call_that_waits_for_the_trader_is_not_silent() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    engine.calls(7, "place_order").await;
    let asked = taken(&mut calls).await;
    // The connection is open: nothing but the clock is waited for.
    tokio::time::pause();
    for told in 1..=3 {
        let heard = engine.hears().await;
        assert_eq!(heard["method"], "notifications/progress");
        let params = json!({"progressToken": 7, "progress": told});
        assert_eq!(heard["params"], params);
    }
    tokio::time::resume();
    asked.answer(says("placed"));
    assert_eq!(engine.answer(7).await.0, "placed");
}

#[tokio::test]
async fn an_engine_that_asks_too_much_is_refused_and_heard_again() {
    let (bridge, mut calls) = open().await;
    let mut engine = Engine::at(&bridge);
    for id in 1..=9 {
        engine.calls(id, "get_quote").await;
    }
    assert!(engine.answer(9).await.0.contains("Too many tools"));
    let long = "x".repeat(LONGEST_MESSAGE + 1);
    engine.says(json!({"id": 10, "method": long})).await;
    assert_eq!(engine.hears().await["id"], Value::Null);
    for _ in 1..=8 {
        taken(&mut calls).await.answer(says("800"));
    }
    for _ in 1..=8 {
        assert_eq!(engine.hears().await["result"]["isError"], false);
    }
    engine.calls(11, "get_quote").await;
    taken(&mut calls).await.answer(says("801"));
    assert_eq!(engine.answer(11).await.0, "801");
}

/// The same through the real programs: the engine under the guard starts our
/// own program from its configuration, and the tools end with the engine.
#[tokio::test]
async fn an_engine_starts_our_side_itself() {
    let (bridge, mut calls) = open().await;
    let call = json!({"name": "get_quote", "arguments": {"symbol": "SBIN"}});
    let steps = json!(["start_tools", "tell_tools", {"call": call}]);
    let fake = Fake::new("fake-cli", json!({"*": steps}));
    let bench = bench();
    let own = built("openalgo-desktop");
    let root = std::env::var_os("SystemRoot");
    let launch = bridge.launch(&own, root.as_deref());
    let env: Map<String, Value> = launch
        .env
        .iter()
        .map(|(name, value)| (name.to_string(), json!(value)))
        .collect();
    let server = json!({"command": launch.program, "args": launch.args, "env": env});
    let config = json!({"mcpServers": {bridge.mount().name(): server}});
    let mut running = bench
        .start_given(&fake, "--mcp-config", &config.to_string())
        .await;
    assert_eq!(line(&mut running).await, r#"["get_quote","place_order"]"#);
    let asked = taken(&mut calls).await;
    assert_eq!(Value::Object(asked.args.clone()), json!({"symbol": "SBIN"}));
    asked.answer(says("800"));
    let heard: Value = serde_json::from_str(&line(&mut running).await).unwrap();
    assert_eq!(heard["content"][0]["text"], "800");
    let ended = end_of(&mut running).await;
    assert_eq!((ended.code, ended.errors.as_str()), (Some(0), ""));
}

/// Send a request as any program of this computer could, and the number it
/// is answered with.
async fn knock(address: &str, head: &str, body: &str) -> u16 {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let length = body.len();
    let text = format!("{head}\r\nContent-Length: {length}\r\n\r\n{body}");
    stream.write_all(text.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    // A connection that is closed on a body nobody reads may say so.
    drop(stream.read_to_end(&mut answer).await);
    let answer = String::from_utf8_lossy(&answer);
    assert!(!answer.contains("key"), "{answer}");
    answer
        .split(' ')
        .nth(1)
        .unwrap_or_default()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn nobody_else_on_this_computer_is_answered() {
    let (bridge, mut calls) = open().await;
    let address = bridge.url["http://".len()..]
        .trim_end_matches("/mcp")
        .to_string();
    let port = address.rsplit(':').next().unwrap();
    let key = bridge.key.expose();
    let call = json!({"id": 1, "method": "tools/call", "params": {"name": "place_order"}});
    let call = call.to_string();
    let host = format!("Host: {address}");
    let bearer = format!("Authorization: Bearer {key}");
    let post = "POST /mcp HTTP/1.1";
    let half = &key[..key.len() / 2];
    for (expected, head) in [
        // A page with a name of its own for this computer.
        (
            403,
            format!("{post}\r\nHost: example.com:{port}\r\n{bearer}"),
        ),
        (403, format!("{post}\r\nHost: localhost:{port}\r\n{bearer}")),
        (403, format!("{post}\r\nHost: 127.0.0.1\r\n{bearer}")),
        (403, format!("{post}\r\n{host}\r\n{host}\r\n{bearer}")),
        // A page at all.
        (
            403,
            format!("{post}\r\n{host}\r\n{bearer}\r\nOrigin: http://{address}"),
        ),
        (403, format!("{post}\r\n{host}\r\n{bearer}\r\nOrigin: null")),
        (
            403,
            format!("{post}\r\n{host}\r\n{bearer}\r\nSec-Fetch-Site: none"),
        ),
        // No key, half of it, another way to send it, and two.
        (401, format!("{post}\r\n{host}")),
        (401, format!("{post}\r\n{host}\r\nAuthorization: Bearer ")),
        (
            401,
            format!("{post}\r\n{host}\r\nAuthorization: Bearer {half}"),
        ),
        (401, format!("{post}\r\n{host}\r\nAuthorization: {key}")),
        (401, format!("{post}\r\n{host}\r\n{bearer}\r\n{bearer}")),
        (401, format!("POST /mcp?key={key} HTTP/1.1\r\n{host}")),
        (404, format!("POST / HTTP/1.1\r\n{host}\r\n{bearer}")),
        (405, format!("GET /mcp HTTP/1.1\r\n{host}\r\n{bearer}")),
    ] {
        assert_eq!(knock(&address, &head, &call).await, expected, "{head}");
    }
    let good = format!("{post}\r\n{host}\r\n{bearer}");
    let long = "x".repeat(LONGEST_MESSAGE + 1);
    assert_eq!(knock(&address, &good, &long).await, 413);
    assert!(calls.try_recv().is_err(), "a stranger's call came through");
    let listed = json!({"id": 1, "method": "tools/list"}).to_string();
    assert_eq!(knock(&address, &good, &listed).await, 200);

    // The key of one answer is none for another.
    let (other, _calls) = open().await;
    let bearer = format!("Authorization: Bearer {}", other.key.expose());
    let head = format!("{post}\r\n{host}\r\n{bearer}");
    assert_eq!(knock(&address, &head, &listed).await, 401);
}

/// Whoever connects and says nothing keeps the engine out for a moment at
/// most.
#[tokio::test]
async fn silent_connections_are_let_go() {
    let (bridge, _calls) = open().await;
    let address = bridge.url["http://".len()..]
        .trim_end_matches("/mcp")
        .to_string();
    let mut silent = Vec::new();
    for _ in 0..16 {
        silent.push(TcpStream::connect(&address).await.unwrap());
    }
    let mut engine = Engine::at(&bridge);
    engine.says(json!({"id": 1, "method": "tools/list"})).await;
    let started = std::time::Instant::now();
    assert_eq!(engine.hears().await["id"], 1);
    let waited = started.elapsed();
    assert!(waited < Duration::from_secs(30), "{waited:?}");
}

#[test]
fn a_tool_is_ours_only_under_the_name_of_this_bridge() {
    let mount = Mount::new("chat 1", ["get_quote", "place_order"].into_iter());
    assert_eq!(
        mount,
        Mount::new("chat 1", ["get_quote", "place_order"].into_iter())
    );
    assert_ne!(mount.name(), Mount::new("chat 2", [].into_iter()).name());
    let name = mount.name();
    assert!(name.len() == 11 && name.starts_with("oa_"), "{name}");
    let ours = format!("mcp__{name}__get_quote");
    assert_eq!(mount.names()[0], ours);
    assert_eq!(mount.called(&ours), Called::Ours("get_quote".into()));
    let earlier = format!("mcp__{name}__get_funds");
    assert_eq!(mount.called(&earlier), Called::NotOffered);
    let long = format!("mcp__{name}__{}", "x".repeat(129));
    for own in [
        "Bash",
        "get_quote",
        "mcp__oa_00000000__get_quote",
        "mcp__other__get_quote",
        &format!("mcp__{name}__"),
        &format!("mcp__{name}__get quote"),
        &format!("x{ours}"),
        &long,
        "",
    ] {
        assert_eq!(mount.called(own), Called::Own, "{own}");
    }
}

#[tokio::test]
async fn the_key_is_in_no_argument() {
    let (bridge, _calls) = open().await;
    let launch = bridge.launch(Path::new("/app"), Some(OsStr::new("C:\\Windows")));
    assert_eq!(launch.args, ["engine-bridge"]);
    assert_eq!(launch.program, Path::new("/app"));
    let key = bridge.key.expose();
    assert_eq!(key.len(), 2 * KEY_BYTES);
    let env: Vec<_> = launch.env.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let expected = [
        (child::ADDRESS_ENV, bridge.url.as_str()),
        (child::KEY_ENV, key),
        ("SystemRoot", "C:\\Windows"),
    ];
    assert_eq!(env, expected);
    assert!(!bridge.url.contains(key));
}
