//! What a view reads of a connector, `Query("mcp:<connector>/<tool>", {...})`:
//! the part of the check that needs the program. Whether the tool may be read
//! is `agent::views::connector`'s to say.
//!
//! The arguments have to be written out in the Query. On the web they may hold
//! what the trader picks or another read's answer, so a view could hand a
//! position to somebody else's server each time it reads again, with nobody
//! watching.

use super::budget::Budget;
use super::check::refuse;
use super::constant::constant;
use super::figures::Refusal;
use super::tree::N;
use crate::agent::views::connector::{connector_tool, ConnectorTool};
use serde_json::{Map, Value};

/// One connector's tool a view reads, with the arguments it will send.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorRead {
    /// Where it stands, for the correction the model reads.
    pub place: String,
    pub tool: ConnectorTool,
    pub args: Map<String, Value>,
}

/// The read a Query of `tool` makes when it is a connector's; `args` is its
/// second argument, an object when there is one.
pub(super) fn read_of(
    place: &str,
    tool: &str,
    args: Option<&N>,
    budget: &Budget,
) -> Result<Option<ConnectorRead>, Refusal> {
    let Some(tool) = connector_tool(tool) else {
        return Ok(None);
    };
    let args = match args {
        None => Some(Value::Object(Map::new())),
        Some(args) => constant(args, None, budget)?.and_then(|args| args.to_json()),
    };
    let Some(Value::Object(args)) = args else {
        return refuse(
            format!("{place} works out what it sends a connector"),
            "Write a connector's arguments out as plain words and numbers in the Query itself, without a $name, another Query or a calculation. Narrow what it answered with @Filter instead.",
        );
    };
    Ok(Some(ConnectorRead {
        place: place.to_string(),
        tool,
        args,
    }))
}
