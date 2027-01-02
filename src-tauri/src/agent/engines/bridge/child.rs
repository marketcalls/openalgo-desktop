//! `openalgo-desktop engine-bridge`: OpenAlgo's tools as an engine starts
//! them, a server that speaks MCP on its input and output.
//!
//! It passes what the engine asks for to the app that opened the bridge
//! (`super::http`) and the answers back, and knows nothing of a tool, the
//! trader or the chat. It opens no file and no listener, and writes nothing
//! but answers. It ends when the engine closes its input.
//!
//! - The address and the key are in its environment, not among its
//!   arguments: a command line can be read by every program of this computer.
//! - It talks to this computer alone, whatever it is told, and never through
//!   a proxy the engine's surroundings name.
//! - A call may wait ten minutes for the trader. An engine gives up on one
//!   that is silent, so a call that asks for it hears every [`PROGRESS`]
//!   that it is still waited for.
//! - A call the engine withdraws is withdrawn from the app, by closing its
//!   connection.
//! - An answer that is lost is never called a call that did not run: it may
//!   have been an order.

use super::rpc::{self, Said};
use super::{Answer, LONGEST_MESSAGE};
use crate::agent::engines::programs::lines::{Bounds, Lines, Read};
use crate::mcp::stdio::read_capped;
use crate::security::Secret;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinError, JoinSet};
use tokio::time::{interval_at, Instant};

pub const COMMAND: &str = "engine-bridge";
pub const ADDRESS_ENV: &str = "OPENALGO_BRIDGE_ADDRESS";
pub const KEY_ENV: &str = "OPENALGO_BRIDGE_KEY";

/// How it ends without an address and a key it can use.
const NO_BRIDGE: i32 = 2;
const NOT_STARTED: i32 = 1;

const PROGRESS: Duration = Duration::from_secs(20);
/// Requests the app is asked at a time.
const AT_ONCE: usize = 8;
const TO_CONNECT: Duration = Duration::from_secs(5);
/// Longer than any answer of an engine may take.
const LONGEST_ANSWER: Duration = Duration::from_secs(3600);

const TOO_MANY: &str = "Too many tools were called at once, so this one was not run. Call it \
                        again when an earlier one has answered.";
const NOT_RUN: &str =
    "OpenAlgo has closed the tools of this reply, so the call was not run. Do not call it again.";
const ANSWER_LOST: &str = "OpenAlgo received this call, but its answer was lost. If the call \
                           placed, changed or cancelled an order, it may have taken effect. Do \
                           not repeat it: tell the trader to check the order book.";

/// The app, as the child reaches it.
struct Host {
    http: reqwest::Client,
    address: String,
    key: Secret,
}

/// Why the app's answer is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    /// The app has done nothing.
    Refused,
    /// It was asked, and may have done it.
    Answer,
}

impl Host {
    fn new(address: &str, key: Secret) -> Option<Self> {
        let at = url::Url::parse(address).ok()?;
        let here = at.host() == Some(url::Host::Ipv4(super::http::HERE));
        if at.scheme() != "http" || !here || at.port().is_none() || key.is_empty() {
            return None;
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(TO_CONNECT)
            .timeout(LONGEST_ANSWER)
            .build()
            .ok()?;
        Some(Self {
            http,
            address: address.to_string(),
            key,
        })
    }

    async fn ask(&self, message: Vec<u8>) -> Result<Value, Lost> {
        let sent = self
            .http
            .post(&self.address)
            .bearer_auth(self.key.expose())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(message)
            .send()
            .await;
        match sent {
            Ok(answer) if answer.status() == reqwest::StatusCode::OK => {
                read_capped(answer).await.ok_or(Lost::Answer)
            }
            // It refuses before it looks at what it is asked.
            Ok(_) => Err(Lost::Refused),
            Err(e) if e.is_connect() || e.is_builder() => Err(Lost::Refused),
            Err(_) => Err(Lost::Answer),
        }
    }
}

/// A request that is passed on.
struct Passed {
    id: Value,
    call: bool,
    /// What to name when the engine is told that the call still waits.
    progress: Option<Value>,
    message: Vec<u8>,
}

impl Passed {
    /// The answer to a request the app has none for.
    fn without(&self, why: &str) -> Value {
        match self.call {
            true => rpc::answered(
                &self.id,
                &Answer {
                    text: why.to_string(),
                    failed: true,
                },
            ),
            false => rpc::internal(&self.id, why),
        }
    }

    /// Ask the app, and say what it answered.
    async fn on(mut self, host: Arc<Host>, say: mpsc::Sender<Value>) {
        let asked = host.ask(std::mem::take(&mut self.message));
        tokio::pin!(asked);
        let mut every = interval_at(Instant::now() + PROGRESS, PROGRESS);
        let mut told = 0_u64;
        let answer = loop {
            let waits = tokio::select! {
                answer = &mut asked => break answer,
                _ = every.tick() => self.progress.as_ref(),
            };
            if let Some(token) = waits {
                told += 1;
                let params = json!({"progressToken": token, "progress": told});
                let method = "notifications/progress";
                let note = json!({"jsonrpc": "2.0", "method": method, "params": params});
                drop(say.send(note).await);
            }
        };
        let answer = answer.unwrap_or_else(|lost| match lost {
            Lost::Refused => self.without(NOT_RUN),
            Lost::Answer => self.without(ANSWER_LOST),
        });
        drop(say.send(answer).await);
    }
}

/// What the app is being asked, by the engine's number for it.
struct Waiting {
    host: Arc<Host>,
    say: mpsc::Sender<Value>,
    tasks: JoinSet<String>,
    by_id: HashMap<String, AbortHandle>,
}

impl Waiting {
    /// Take a line of the engine; what can be answered at once is.
    fn take(&mut self, line: Vec<u8>) -> Option<Value> {
        let passed = match rpc::read(&line) {
            Said::Answered(answer) => return Some(answer),
            Said::Noted => return None,
            Said::Withdrawn(id) => {
                if let Some(call) = self.by_id.remove(&id.to_string()) {
                    call.abort();
                }
                return None;
            }
            Said::List(id) => Passed {
                id,
                call: false,
                progress: None,
                message: line,
            },
            Said::Call { id, progress, .. } => Passed {
                id,
                call: true,
                progress,
                message: line,
            },
        };
        while let Some(done) = self.tasks.try_join_next() {
            self.forget(done);
        }
        if self.tasks.len() >= AT_ONCE {
            return Some(passed.without(TOO_MANY));
        }
        let id = passed.id.to_string();
        let done = id.clone();
        let on = passed.on(self.host.clone(), self.say.clone());
        let task = self.tasks.spawn(async move {
            on.await;
            done
        });
        self.by_id.insert(id, task);
        None
    }

    /// One that was withdrawn has left the list already.
    fn forget(&mut self, done: Result<String, JoinError>) {
        if let Ok(id) = done {
            self.by_id.remove(&id);
        }
    }
}

async fn write(to: &mut (impl AsyncWrite + Unpin), message: &Value) -> std::io::Result<()> {
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    to.write_all(&line).await?;
    to.flush().await
}

/// Pass on until the engine closes its side; the exit code.
pub async fn serve(
    address: &str,
    key: Secret,
    from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
) -> i32 {
    let Some(host) = Host::new(address, key) else {
        return NO_BRIDGE;
    };
    let bounds = Bounds {
        line: LONGEST_MESSAGE,
        all: usize::MAX,
    };
    let mut lines = Lines::new(from, bounds);
    let (say, mut said) = mpsc::channel(AT_ONCE);
    let mut waiting = Waiting {
        host: Arc::new(host),
        say,
        tasks: JoinSet::new(),
        by_id: HashMap::new(),
    };
    loop {
        let answer = tokio::select! {
            read = lines.next() => match read {
                Read::Line(line) if line.iter().all(u8::is_ascii_whitespace) => None,
                Read::Line(line) => waiting.take(line),
                Read::TooLong => Some(rpc::unreadable()),
                Read::TooMuch | Read::Closed => return 0,
            },
            answer = said.recv() => answer,
            Some(done) = waiting.tasks.join_next() => {
                waiting.forget(done);
                None
            }
        };
        if let Some(answer) = answer {
            if write(&mut to, &answer).await.is_err() {
                return 0;
            }
        }
    }
}

/// Entry point (called from `main` before Tauri starts). Returns the exit
/// code.
pub fn main() -> i32 {
    let given = |name| std::env::var(name).unwrap_or_default();
    let (address, key) = (given(ADDRESS_ENV), Secret::new(given(KEY_ENV)));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return NOT_STARTED;
    };
    let (input, output) = (tokio::io::stdin(), tokio::io::stdout());
    let code = runtime.block_on(serve(&address, key, input, output));
    // A read of the input cannot be ended, and is not waited for.
    runtime.shutdown_background();
    code
}

#[cfg(test)]
mod tests;
