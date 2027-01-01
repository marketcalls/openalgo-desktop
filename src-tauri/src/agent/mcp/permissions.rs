//! What a connector's tools may do without the trader: allow, ask first or
//! blocked (the web's `services/agent/mcp/permissions.py`).
//!
//! Each connector has a default and the tools the trader set one by one; a
//! tool without its own setting takes the default.
//!
//! - [`Permission::Allow`]: the Agent calls the tool on its own.
//! - [`Permission::Ask`]: it runs only after the trader approved the exact
//!   request.
//! - [`Permission::Block`]: the Agent is never told of it, and a call naming
//!   it is refused before anything is sent.
//!
//! **Where this is stricter than the web** (`docs/web-sync`, connectors of
//! 2027-01-01):
//!
//! - **What may act always asks.** The web lets a trader allow any tool that
//!   is not named for an action, and allows them all at first. Here a tool of
//!   a connector the trader added can be allowed only while its server marks
//!   it as only reading and not as deleting ([`locked`]).
//! - **An Allow is for the tool as the trader saw it.** What is allowed is
//!   kept with the tool's [`fingerprint`]; one the server adds later, or whose
//!   description, arguments or marks it changes, or who it says may call it,
//!   asks first until the trader allows it again ([`Review`]). On the web it goes on running. What the
//!   page cannot show whole is not allowed at all (`saved_tools`).
//! - **Another address keeps what holds a tool back and nothing else.** Ask
//!   first and Blocked stay, by the tool's name; every Allow goes, and the
//!   test there allows nothing by itself ([`Permissions::elsewhere`]). The
//!   web forgets a Block too, and its default of Allow then runs the tool.
//!
//! A module's tools were read by OpenAlgo's review, so neither rule is for
//! them: the trader can still set one to ask first or block it.

use super::listing::{tool_name, Tool};
use super::registry::{hint, Connector, McpServerSpec};
use super::{apps, tool_names};
use crate::agent::conversations::store::iso;
use crate::agent::reply::Refusal;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The fields of a PATCH this module reads, the web's names.
pub const DEFAULT_FIELD: &str = "default_permission";
pub const TOOLS_FIELD: &str = "permissions";
/// Desktop: the test whose list of tools the trader chose from.
const SEEN_FIELD: &str = "tested_at";

/// What a passing test saves a tool's [`fingerprint`] under, and the
/// arguments the Agent is told of.
pub const SAVED_FINGERPRINT: &str = "fingerprint";
pub const SAVED_ARGUMENTS: &str = "input_schema";
/// True on a saved tool whose text was too long to save, so that the page
/// cannot show it (`saved_tools`).
pub const UNSHOWN: &str = "unshown";

const NAMED_FOR_ACTION: &str = "Its name says it places, modifies, cancels, exits or transfers something, so it always asks you first.";
const DELETES: &str =
    "Its service says it deletes or overwrites something, so it always asks you first.";
const UNMARKED: &str = "Its service does not say that it only reads, so it always asks you first.";
const TOO_LONG: &str =
    "What its service says about it is too long to show here, so it always asks you first.";
const UNREAD: &str =
    "What its service says about it was not read yet, so it asks you first. Test the connector again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    #[default]
    Allow,
    Ask,
    Block,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::Allow => "allow",
            Permission::Ask => "ask",
            Permission::Block => "block",
        }
    }

    pub fn named(name: &str) -> Option<Permission> {
        [Permission::Allow, Permission::Ask, Permission::Block]
            .into_iter()
            .find(|p| p.as_str() == name)
    }
}

/// What the trader set for one connector.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permissions {
    pub default: Permission,
    /// The tools with a setting of their own.
    pub own: BTreeMap<String, Permission>,
    /// The [`fingerprint`] each allowed tool had when the trader allowed it.
    pub accepted: BTreeMap<String, String>,
}

impl Permissions {
    /// The tool's own setting, else the connector's default.
    pub fn chosen(&self, tool: &str) -> Permission {
        self.own.get(tool).copied().unwrap_or(self.default)
    }

    /// What is left of them when the connector moves to another address:
    /// every tool that is not blocked asks first until it is allowed there.
    pub fn elsewhere(&self) -> Permissions {
        let held = self.own.iter().filter(|(_, p)| **p != Permission::Allow);
        Permissions {
            default: self.default,
            own: held.map(|(tool, p)| (tool.clone(), *p)).collect(),
            accepted: BTreeMap::new(),
        }
    }

    /// Without an Allow for what the page cannot show of the tools `saved`
    /// by the last test. A call reads the tool from its server, which knows
    /// nothing of the page, so the page and the call are held to this one
    /// list; a tool that can be shown again is then a new one.
    pub fn of_shown(mut self, saved: &[Value]) -> Permissions {
        let saved = saved.iter().filter_map(Value::as_object);
        for tool in saved.filter(|tool| saved_fingerprint(tool).is_none()) {
            self.accepted.remove(tool_name(tool));
        }
        self
    }
}

/// Why an Allow does not hold for a tool as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    /// The trader has not allowed it yet: the server lists it since, or the
    /// connector moved to another address.
    New,
    /// The server describes it otherwise than when the trader allowed it.
    Changed,
}

impl Review {
    pub fn as_str(self) -> &'static str {
        match self {
            Review::New => "new",
            Review::Changed => "changed",
        }
    }
}

/// What calling one tool does now, and what decided it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub permission: Permission,
    /// Why it can never be allowed.
    pub locked: Option<&'static str>,
    pub review: Option<Review>,
}

/// A tool as its server describes it, in one value: its name, title,
/// description, arguments and marks, and who may call it, whatever their
/// order.
pub fn fingerprint(tool: &Tool) -> String {
    let mut told: Map<String, Value> =
        ["name", "title", "description", "inputSchema", "annotations"]
            .iter()
            .filter_map(|field| Some((field.to_string(), tool.get(*field)?.clone())))
            .collect();
    told.extend(apps::stated(tool).map(|who| ("visibility".to_string(), who)));
    hex::encode(Sha256::digest(Value::Object(told).to_string().as_bytes()))
}

/// The fingerprint a passing test saved with a tool, or `None` for one whose
/// words it did not save: nobody could read what an Allow would be for.
pub fn saved_fingerprint(tool: &Tool) -> Option<&str> {
    tool.get(SAVED_ARGUMENTS)?;
    tool.get(SAVED_FINGERPRINT)?.as_str()
}

/// Why a tool always asks first and can never be allowed, or `None` when it
/// may be.
pub fn locked(spec: &McpServerSpec, tool: &Tool) -> Option<&'static str> {
    if tool_names::is_named_for_action(tool_name(tool)) {
        return Some(NAMED_FOR_ACTION);
    }
    if !spec.added {
        return None;
    }
    if hint(tool, "destructiveHint") == Some(true) {
        return Some(DELETES);
    }
    if hint(tool, "readOnlyHint") != Some(true) {
        return Some(UNMARKED);
    }
    if tool.get(UNSHOWN) == Some(&Value::Bool(true)) {
        return Some(TOO_LONG);
    }
    let words_missing = tool.contains_key(SAVED_FINGERPRINT) && !tool.contains_key(SAVED_ARGUMENTS);
    words_missing.then_some(UNREAD)
}

/// What calling `tool` does now. `seen` is its [`fingerprint`] as it is
/// listed; a saved one may have none, and is then held to be new.
pub fn standing(spec: &McpServerSpec, tool: &Tool, seen: Option<&str>) -> Standing {
    let name = tool_name(tool);
    let locked = locked(spec, tool);
    let chosen = spec.permissions.chosen(name);
    let review = if spec.added && locked.is_none() && chosen == Permission::Allow {
        match spec.permissions.accepted.get(name) {
            Some(accepted) if Some(accepted.as_str()) == seen => None,
            Some(_) => Some(Review::Changed),
            None => Some(Review::New),
        }
    } else {
        None
    };
    let held = locked.is_some() || review.is_some();
    Standing {
        permission: if chosen == Permission::Allow && held {
            Permission::Ask
        } else {
            chosen
        },
        locked,
        review,
    }
}

/// The fingerprints of the tools a passing test listed: what the trader
/// accepts by adding the connector. Nothing else accepts a whole list.
pub fn all_accepted(tools: &[Value]) -> BTreeMap<String, String> {
    tools
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|tool| {
            Some((
                tool_name(tool).to_string(),
                saved_fingerprint(tool)?.to_string(),
            ))
        })
        .collect()
}

fn unreadable() -> Refusal {
    Refusal::bad_request("permissions must map each tool name to allow, ask, block or null.")
}

/// One tool's new setting, checked as the web checks it.
fn checked(
    connector: &Connector,
    listed: &[Tool],
    name: &str,
    wanted: &Value,
) -> Result<Option<Permission>, Refusal> {
    let permission = match wanted {
        Value::Null => None,
        Value::String(word) => Some(Permission::named(word).ok_or_else(unreadable)?),
        _ => return Err(unreadable()),
    };
    let short: String = name.chars().take(64).collect();
    if tool_names::is_trading_action(name) {
        let words = format!(
            "{} looks like an order or money action. Orders go only through OpenAlgo's own order tools, so a connector's tool of that kind is never offered.",
            short
        );
        return Err(Refusal::new(409, words, None));
    }
    let Some(tool) = listed.iter().find(|tool| tool_name(tool) == name) else {
        return Err(Refusal::bad_request(format!(
            "{} is not one of {}'s tools. Test the connector again.",
            short, connector.spec.title
        )));
    };
    match locked(&connector.spec, tool) {
        Some(reason) if permission == Some(Permission::Allow) => {
            let words = format!(
                "{} cannot be set to Allow. {} Set it to Ask first or Blocked.",
                short, reason
            );
            Err(Refusal::new(409, words, None))
        }
        _ => Ok(permission),
    }
}

/// Whether the trader chose from the list of tools that is saved now: a page
/// that says which test it showed is refused when another one has run since.
fn same_list(connector: &Connector, body: &Map<String, Value>) -> bool {
    let saved = connector
        .row
        .as_ref()
        .and_then(|r| r.last_tested_at.as_deref());
    body.get(SEEN_FIELD)
        .is_none_or(|seen| *seen == saved.map_or(Value::Null, iso))
}

/// The permissions of `connector` after a PATCH, every tool and state
/// checked against the connector as it is saved now. A tool the change names
/// that ends up allowed is accepted as it is listed now, and a new default
/// of Allow accepts every tool that takes it.
pub fn changed(connector: &Connector, body: &Map<String, Value>) -> Result<Permissions, Refusal> {
    if !same_list(connector, body) {
        return Err(Refusal::new(409, super::store::CHANGED, None));
    }
    let listed = connector.tools();
    let mut permissions = connector.spec.permissions.clone();
    if let Some(wanted) = body.get(DEFAULT_FIELD) {
        permissions.default = wanted.as_str().and_then(Permission::named).ok_or_else(|| {
            Refusal::bad_request("default_permission must be allow, ask or block.")
        })?;
    }
    let nothing = Map::new();
    let named = match body.get(TOOLS_FIELD) {
        None => &nothing,
        Some(Value::Object(tools)) => tools,
        Some(_) => return Err(unreadable()),
    };
    for (name, wanted) in named {
        match checked(connector, &listed, name, wanted)? {
            Some(permission) => permissions.own.insert(name.clone(), permission),
            None => permissions.own.remove(name),
        };
    }
    for tool in &listed {
        let name = tool_name(tool);
        let takes_default = body.contains_key(DEFAULT_FIELD) && !permissions.own.contains_key(name);
        let decided = named.contains_key(name) || takes_default;
        if decided && permissions.chosen(name) == Permission::Allow {
            if let Some(seen) = saved_fingerprint(tool) {
                permissions.accepted.insert(name.into(), seen.into());
            }
        }
    }
    Ok(permissions)
}
