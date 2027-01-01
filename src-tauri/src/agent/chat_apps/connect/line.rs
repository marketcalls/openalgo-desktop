//! The websocket of a connection: JSON texts, one way and the other, and a
//! word now and then so that a line that died quietly is noticed.

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{interval_at, timeout, Instant, Interval};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async_with_config, MaybeTlsStream, WebSocketStream};

/// The largest frame that is read (the web's `max_size`).
const MOST_BYTES: usize = 4 * 1024 * 1024;
const OPEN_WITHIN: Duration = Duration::from_secs(15);
const SEND_WITHIN: Duration = Duration::from_secs(10);
const CLOSE_WITHIN: Duration = Duration::from_secs(1);
/// How often the other side is asked for a sign of life. Nothing at all from
/// one to the next, and the line is dead.
const ASK_EVERY: Duration = Duration::from_secs(30);

/// Why a connection ended.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::agent::chat_apps) enum Ended {
    /// The app refuses it for good: what the trader has to change.
    Refused(&'static str),
    /// The app asks for a new one.
    Asked,
    /// It closed the socket, with this code.
    Closed(Option<u16>),
    /// It broke: why, for the log. SECURITY: never an error's own text, which
    /// can quote an address with a ticket in it.
    Lost(&'static str),
}

pub(in crate::agent::chat_apps) struct Line {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    ask: Interval,
    /// Something came since the last ask.
    heard: bool,
}

impl Line {
    pub(in crate::agent::chat_apps) async fn open(address: &str) -> Result<Line, Ended> {
        let bounds = WebSocketConfig {
            max_message_size: Some(MOST_BYTES),
            max_frame_size: Some(MOST_BYTES),
            ..WebSocketConfig::default()
        };
        let opening = connect_async_with_config(address, Some(bounds), false);
        match timeout(OPEN_WITHIN, opening).await {
            Ok(Ok((socket, _))) => Ok(Line {
                socket,
                ask: interval_at(Instant::now() + ASK_EVERY, ASK_EVERY),
                heard: true,
            }),
            Ok(Err(_)) => Err(Ended::Lost("its socket could not be opened")),
            Err(_) => Err(Ended::Lost("its socket did not open in time")),
        }
    }

    /// The next JSON object that arrives.
    pub(in crate::agent::chat_apps) async fn next(&mut self) -> Result<Value, Ended> {
        loop {
            let frame = tokio::select! {
                frame = self.socket.next() => frame,
                _ = self.ask.tick() => {
                    if !std::mem::take(&mut self.heard) {
                        return Err(Ended::Lost("nothing was heard of it"));
                    }
                    self.put(Message::Ping(Vec::new())).await?;
                    continue;
                }
            };
            self.heard = true;
            match frame {
                Some(Ok(Message::Text(text))) => {
                    let read = serde_json::from_str::<Value>(&text).ok();
                    if let Some(read) = read.filter(Value::is_object) {
                        return Ok(read);
                    }
                }
                Some(Ok(Message::Close(why))) => {
                    return Err(Ended::Closed(why.map(|why| why.code.into())));
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return Err(Ended::Lost("its socket closed")),
            }
        }
    }

    pub(in crate::agent::chat_apps) async fn send(&mut self, what: &Value) -> Result<(), Ended> {
        self.put(Message::Text(what.to_string())).await
    }

    async fn put(&mut self, message: Message) -> Result<(), Ended> {
        match timeout(SEND_WITHIN, self.socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(Ended::Lost("nothing could be sent to it")),
        }
    }

    /// Say goodbye, for a moment; the socket is closed either way.
    pub(super) async fn close(mut self) {
        let _ = timeout(CLOSE_WITHIN, self.socket.close(None)).await;
    }
}
