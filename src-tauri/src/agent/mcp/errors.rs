//! What an external data call can fail with (the web's `McpError` family in
//! `services/agent/mcp/client.py`).
//!
//! Every error carries a sentence a trader can read (the cause in plain
//! words and what to do next) and, apart from it, the technical detail for
//! the log. Status codes and protocol words never reach the sentence.
//!
//! The web's `McpBusy` (its own web server too busy to send the request)
//! has no counterpart: the desktop sends from the Agent's own task.

use super::registry::McpServerSpec;
use std::time::Duration;

/// What went wrong, as the toolkit's result names it.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Not reached, or a server-side error (`unavailable`).
    Unavailable,
    /// Paused by the circuit breaker (`paused`) for about this long.
    Paused(Duration),
    /// Connected, but no answer in time (`timed_out`).
    TimedOut,
    /// The server took a tool call and its answer did not come in time
    /// (`no_answer`). It may still be running it, so it is never sent again,
    /// and a slow tool says nothing about whether the server is up.
    NoAnswer,
    /// The server ran the tool and reported failure, or refused its name or
    /// arguments (`tool_error`); the server's own words, third-party text.
    Tool(String),
    /// The server turned the request away for want of a credential it
    /// accepts (HTTP 401 or 403), `sign_in` when it named a browser sign-in
    /// (`protocol_error`).
    Refused { sign_in: bool, status: u16 },
    /// The trader has to sign in to the connector first, or again when
    /// `expired` (`sign_in_needed`). Nothing was sent.
    SignIn { expired: bool },
    /// The connector was edited, switched off or deleted while the message
    /// was running, so nothing was sent (`changed`).
    Changed,
    /// The answer was stopped before an approved request left, so nothing was
    /// sent (`stopped`).
    Stopped,
    /// An answer this client cannot use (`protocol_error`); the HTTP status
    /// when the server refused the request outright, else 0.
    Protocol(u16),
}

/// One failure: its kind, the trader's sentence and the log's detail.
#[derive(Debug, Clone, PartialEq)]
pub struct McpError {
    pub kind: Kind,
    pub message: String,
    pub detail: String,
    /// A tool call failed after the server may have received it, so it may
    /// have run, and must not simply be sent again.
    pub may_have_run: bool,
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl McpError {
    /// The short code the toolkit puts in its result.
    pub fn code(&self) -> &'static str {
        match self.kind {
            Kind::Unavailable => "unavailable",
            Kind::Paused(_) => "paused",
            Kind::TimedOut => "timed_out",
            Kind::NoAnswer => "no_answer",
            Kind::Tool(_) => "tool_error",
            Kind::Refused { .. } | Kind::Protocol(_) => "protocol_error",
            Kind::SignIn { .. } => "sign_in_needed",
            Kind::Changed => "changed",
            Kind::Stopped => "stopped",
        }
    }

    /// The server took a request and what it answered does not say whether it
    /// was done: an answer that cannot be read, an error of its own, or a
    /// redirect that is also how a server answers what it has done.
    pub fn leaves_open(&self) -> bool {
        !self.may_have_run && matches!(self.kind, Kind::Protocol(0 | 301..=303))
    }

    /// A redirect, or a 4xx other than 404 (a firewall's 403, say): every
    /// call would be answered the same way. A 404 is how a server says a
    /// session expired.
    pub fn is_refusal(&self) -> bool {
        match self.kind {
            Kind::Refused { .. } => true,
            Kind::Protocol(status) => (300..500).contains(&status) && status != 404,
            _ => false,
        }
    }

    /// An outage, which counts toward the circuit breaker: the server did
    /// not answer, or refused at the door. A tool error or an unreadable
    /// answer still means the server is up.
    pub fn is_outage(&self) -> bool {
        matches!(
            self.kind,
            Kind::Unavailable | Kind::TimedOut | Kind::Paused(_)
        ) || self.is_refusal()
    }
}

/// The sentence that places an outage with whoever runs the server. The
/// address of a connector the trader added is theirs to check.
fn side(spec: &McpServerSpec) -> String {
    if spec.added {
        return "The service may be down, or its address may be wrong.".to_string();
    }
    let owner = if spec.provider.is_empty() {
        "the service's".to_string()
    } else {
        format!("{}'s", spec.provider)
    };
    format!("The fault is on {} side, not in your setup.", owner)
}

pub fn unreachable(spec: &McpServerSpec, detail: &str) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: format!(
            "{} is not answering right now. {} Try again in a minute or two.",
            spec.title,
            side(spec)
        ),
        detail: detail.into(),
        may_have_run: false,
    }
}

/// A tool call the server took and never answered.
pub fn unanswered(spec: &McpServerSpec, detail: &str) -> McpError {
    McpError {
        kind: Kind::NoAnswer,
        message: format!(
            "{} took the request and did not answer within {} seconds. It may still be running it, so OpenAlgo did not send it again.",
            spec.title,
            spec.call_deadline.as_secs()
        ),
        detail: detail.into(),
        may_have_run: true,
    }
}

/// A tool call that failed after it may have reached the server.
pub fn lost(spec: &McpServerSpec, detail: &str) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: format!(
            "{} failed after it received the request, so it may have run it anyway. OpenAlgo did not send it again. {}",
            spec.title,
            side(spec)
        ),
        detail: detail.into(),
        may_have_run: true,
    }
}

/// A request the trader approved whose answer leaves open whether it was
/// done.
pub fn no_clear_answer(spec: &McpServerSpec, e: McpError) -> McpError {
    McpError {
        message: format!(
            "{} took the request and gave no clear answer, so it may have done it. OpenAlgo did not send it again.",
            spec.title
        ),
        may_have_run: true,
        ..e
    }
}

/// The trader stopped the answer before the request they approved left.
pub fn stopped(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Stopped,
        message: format!(
            "The answer was stopped first, so nothing was sent to {}.",
            spec.title
        ),
        detail: "stopped before it was sent".into(),
        may_have_run: false,
    }
}

/// A redirect, which is never followed.
pub fn redirected(spec: &McpServerSpec, status: u16) -> McpError {
    McpError {
        kind: Kind::Protocol(status),
        message: format!(
            "{} tried to send this platform to a different address, which OpenAlgo never follows. {} Try again later.",
            spec.title,
            side(spec)
        ),
        detail: format!("HTTP {} redirect not followed", status),
        may_have_run: false,
    }
}

pub fn slow_down(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: format!(
            "{} asked this platform to slow down. Wait a minute and try again.",
            spec.title
        ),
        detail: "HTTP 429".into(),
        may_have_run: false,
    }
}

pub fn timed_out(spec: &McpServerSpec, detail: &str) -> McpError {
    McpError {
        kind: Kind::TimedOut,
        message: format!(
            "{} took too long to answer. {} Try again in a minute or two.",
            spec.title,
            side(spec)
        ),
        detail: detail.into(),
        may_have_run: false,
    }
}

pub fn paused(spec: &McpServerSpec, retry_after: Duration) -> McpError {
    McpError {
        kind: Kind::Paused(retry_after),
        message: format!(
            "{} has not been answering, so it is paused for about {} seconds. {} Try again after that.",
            spec.title,
            retry_after.as_secs() + 1,
            side(spec)
        ),
        detail: "circuit open".into(),
        may_have_run: false,
    }
}

pub fn tool_error(message: String, text: String) -> McpError {
    McpError {
        kind: Kind::Tool(text),
        message,
        detail: "tool reported an error".into(),
        may_have_run: false,
    }
}

/// The server wants a credential it accepts.
pub fn refused(spec: &McpServerSpec, sign_in: bool, status: u16, detail: &str) -> McpError {
    let message = if !spec.added {
        return McpError {
            kind: Kind::Refused { sign_in, status },
            ..protocol(spec, "refused the request", detail, 0)
        };
    } else if spec.signs_in {
        format!(
            "{} turned away the access of your sign-in. Sign in again with an account that may use it.",
            spec.title
        )
    } else if !spec.header_names.is_empty() {
        format!(
            "{} refused the connection with the key it was sent. Check the key and try again.",
            spec.title
        )
    } else if sign_in {
        format!(
            "{} asks you to sign in. Choose Sign in (OAuth) on its Configuration tab.",
            spec.title
        )
    } else {
        format!(
            "{} refused the connection without a key. Save the key the service gave you as a header.",
            spec.title
        )
    };
    McpError {
        kind: Kind::Refused { sign_in, status },
        message,
        detail: detail.into(),
        may_have_run: false,
    }
}

/// The connector is not the one this turn's tools were built from.
pub fn changed(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Changed,
        message: format!(
            "{} was changed or switched off in settings while this message was running, so nothing was sent to it. It is used again from the next message.",
            spec.title
        ),
        detail: "connector changed during the turn".into(),
        may_have_run: false,
    }
}

/// The connector's name resolves to an address OpenAlgo never dials.
pub fn address_refused(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: super::address::REFUSED.into(),
        detail: format!("{} resolves to a refused address", spec.key),
        may_have_run: false,
    }
}

/// A saved header value that cannot be opened: nothing is sent without it.
pub fn key_unreadable(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: format!(
            "The key saved for {} could not be read, so nothing was sent to it. Enter it again in Agent settings, Connectors.",
            spec.title
        ),
        detail: "saved header value unreadable".into(),
        may_have_run: false,
    }
}

/// The connector has no sign-in now: none was made yet, or it `expired`.
pub fn sign_in(spec: &McpServerSpec, expired: bool) -> McpError {
    let message = match expired {
        true => format!(
            "The sign-in to {} has ended, so nothing was sent to it. Reconnect it to go on.",
            spec.title
        ),
        false => format!(
            "{} asks you to sign in first, so nothing was sent to it.",
            spec.title
        ),
    };
    McpError {
        kind: Kind::SignIn { expired },
        message,
        detail: "no sign-in".into(),
        may_have_run: false,
    }
}

/// The access of a sign-in ended and its service did not renew it now.
pub fn not_renewed(spec: &McpServerSpec) -> McpError {
    McpError {
        kind: Kind::Unavailable,
        message: format!(
            "The sign-in to {} could not be renewed just now, so nothing was sent to it. Try again in a moment.",
            spec.title
        ),
        detail: "sign-in not renewed".into(),
        may_have_run: false,
    }
}

pub fn protocol(spec: &McpServerSpec, what: &str, detail: &str, status: u16) -> McpError {
    let next = if spec.added {
        "Check that its address is the server's MCP address, often ending in /mcp."
    } else {
        "The service may have changed; if this keeps happening, report it so the integration can be updated."
    };
    McpError {
        kind: Kind::Protocol(status),
        message: format!("{} {}. {}", spec.title, what, next),
        detail: if detail.is_empty() {
            what.into()
        } else {
            detail.into()
        },
        may_have_run: false,
    }
}
