//! The fake engine as a client of the tools it was given: it starts the
//! server its configuration names, as an engine does, and calls it.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Lines, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Tools {
    /// The name the server has in the configuration.
    name: String,
    /// The key it was given for them.
    key: String,
    _server: Child,
    to: ChildStdin,
    from: Lines<BufReader<ChildStdout>>,
    sent: u64,
}

impl Tools {
    /// Start the one server the file names.
    pub fn start(config: &Path) -> Self {
        let text = std::fs::read_to_string(config).unwrap();
        let config: Value = serde_json::from_str(&text).unwrap();
        let servers = config["mcpServers"].as_object().unwrap();
        assert_eq!(servers.len(), 1, "{text}");
        let (name, server) = servers.iter().next().unwrap();
        let args = server["args"].as_array().unwrap();
        let env = server["env"].as_object().unwrap();
        let mut child = Command::new(server["command"].as_str().unwrap())
            .args(args.iter().map(|a| a.as_str().unwrap()))
            .envs(
                env.iter()
                    .map(|(name, value)| (name, value.as_str().unwrap())),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut tools = Self {
            name: name.clone(),
            key: env["OPENALGO_BRIDGE_KEY"].as_str().unwrap().to_string(),
            to: child.stdin.take().unwrap(),
            from: BufReader::new(child.stdout.take().unwrap()).lines(),
            _server: child,
            sent: 0,
        };
        let about = tools.ask("initialize", json!({"protocolVersion": "2025-06-18"}));
        assert_eq!(about["result"]["serverInfo"]["name"], "openalgo", "{about}");
        tools.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        tools
    }

    fn write(&mut self, message: &Value) {
        writeln!(self.to, "{message}").unwrap();
        self.to.flush().unwrap();
    }

    /// Send a request and do not wait for its answer.
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.sent += 1;
        let id = self.sent;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        loop {
            let line = self.from.next().expect("the tools are gone").unwrap();
            let heard: Value = serde_json::from_str(&line).unwrap();
            if heard["id"] == id {
                return heard;
            }
        }
    }

    pub fn names(&mut self) -> Vec<String> {
        let listed = self.ask("tools/list", json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        let name = |tool: &Value| tool["name"].as_str().unwrap().to_string();
        tools.iter().map(name).collect()
    }

    /// A line with the tools in it as an engine names them: `"$TOOLS"` in a
    /// list is all of them, `$SERVER` the server's name, `$KEY` the key,
    /// `$CUT` and `$REST` its two halves.
    pub fn named_in(&mut self, line: &Value) -> String {
        let all = self.names();
        let full = |tool: &String| format!("\"mcp__{}__{tool}\"", self.name);
        let all: Vec<String> = all.iter().map(full).collect();
        let line = line.to_string().replace("\"$TOOLS\"", &all.join(","));
        line.replace("$SERVER", &self.name)
            .replace("$KEY", &self.key)
            .replace("$CUT", &self.key[..self.key.len() / 2])
            .replace("$REST", &self.key[self.key.len() / 2..])
    }
}
