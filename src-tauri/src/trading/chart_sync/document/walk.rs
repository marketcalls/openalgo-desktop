//! The secrets rule and the one walk over a save (web `document._walk`,
//! `scrub`, `scrub_ids`, `is_private_name`).
//!
//! A member is removed when its name, normalised as openalgo-charts
//! normalises it, is in the library's list, contains `token`, `secret`,
//! `password`, `passwd`, `passphrase`, `apikey`, `privatekey`, `credential`
//! or `webhook`, or equals `pin`, `mpin`, `totp`, `otp`, `jwt` or `bearer`.
//! Every credential the desktop holds is searched for in every value (a
//! string or a number holding one becomes `""`) and every member name (the
//! member is removed), including the context, pane and instrument keys of
//! the drawings (the entry is removed). Both are counted; no value is ever
//! logged.
//!
//! The walk is recursive where the web's is iterative: serde_json bounds a
//! parsed tree at 127 levels, so the stack is too.

use super::super::tree::Node;
use super::super::{limits, ChartSyncError, Key, MIN_SECRET_LENGTH};
use std::collections::HashSet;

/// openalgo-charts@2.7.5 `src/workspace/json.ts:22-27`, verbatim.
pub(super) const PRIVATE_NAMES: &[&str] = &[
    "__proto__",
    "prototype",
    "constructor",
    "apikey",
    "secret",
    "clientsecret",
    "apisecret",
    "password",
    "passwordhash",
    "token",
    "accesstoken",
    "refreshtoken",
    "authtoken",
    "authorization",
    "credentials",
    "credential",
    "auth",
    "armed",
    "oneclick",
    "orders",
    "positions",
    "balances",
    "balance",
    "accountbalance",
    "accountid",
    "account",
];

/// A normalised name containing one of these is removed (the server's wider rule).
pub(super) const PRIVATE_CONTAINS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "apikey",
    "privatekey",
    "credential",
    "webhook",
];

/// A normalised name equal to one of these is removed.
pub(super) const PRIVATE_EQUALS: &[&str] = &["pin", "mpin", "totp", "otp", "jwt", "bearer"];

/// Lower case (Unicode, as Python's `str.lower`), then only `a-z` and `0-9`.
fn normalised(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .collect()
}

/// Whether a member name never reaches the store.
pub(super) fn is_private_name(name: &str) -> bool {
    if PRIVATE_NAMES.contains(&name) {
        return true;
    }
    let normal = normalised(name);
    PRIVATE_NAMES.contains(&normal.as_str())
        || PRIVATE_EQUALS.contains(&normal.as_str())
        || PRIVATE_CONTAINS.iter().any(|part| normal.contains(part))
}

/// The credentials to look for: all of them, and those a number can spell.
#[derive(Default)]
pub(crate) struct Secrets<'a> {
    all: Vec<&'a str>,
    numeric: Vec<&'a str>,
}

/// `^[0-9.eE+-]+$`: a credential a JSON number can spell.
fn numeric(secret: &str) -> bool {
    !secret.is_empty()
        && secret
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
}

/// The values long enough to look for, each once, in order.
pub(super) fn usable<'a>(secrets: &[&'a str]) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    secrets
        .iter()
        .copied()
        .filter(|s| s.chars().count() >= MIN_SECRET_LENGTH && seen.insert(*s))
        .collect()
}

impl<'a> Secrets<'a> {
    pub(crate) fn prepared(all: Vec<&'a str>) -> Self {
        let numeric = all.iter().copied().filter(|s| numeric(s)).collect();
        Secrets { all, numeric }
    }

    fn any(&self) -> bool {
        !self.all.is_empty()
    }

    fn holds(&self, value: &str) -> bool {
        holds(value, &self.all)
    }

    fn scalar_holds(&self, value: &Node) -> bool {
        match value {
            Node::String(s) => self.holds(s),
            // The text the number is stored as.
            Node::Number(n) if !self.numeric.is_empty() => holds(&n.to_string(), &self.numeric),
            _ => false,
        }
    }
}

pub(super) fn holds(value: &str, secrets: &[&str]) -> bool {
    secrets.iter().any(|s| value.contains(s))
}

/// The secrets that could be in some string or name of the parsed body
/// (web `_secrets_to_scan`). A browser writes a letter or digit in a string
/// or a name as itself, so a key made of them that is absent from the source
/// is in none, unless the source spells characters as `\u` escapes, which
/// then needs the full scan. A number is not stored as it was written
/// (`1.2345678e7` is stored as `12345678.0`), so a key a number can spell is
/// always looked for. Skipping the scan keeps the usual save, which holds no
/// key, cheap.
pub(super) fn to_scan<'a>(source: &str, usable: &[&'a str]) -> Vec<&'a str> {
    if source.contains("\\u") {
        return usable.to_vec();
    }
    usable
        .iter()
        .copied()
        .filter(|s| {
            source.contains(s)
                || !s.is_ascii()
                || !s.bytes().all(|b| b.is_ascii_alphanumeric())
                || numeric(s)
        })
        .collect()
}

/// Remove private names and names holding a credential; blank held values.
fn clean_object(entries: &mut Vec<(String, Node)>, secrets: &Secrets) -> (usize, usize) {
    let before = entries.len();
    entries.retain(|(k, _)| !is_private_name(k));
    let private = before - entries.len();
    if !secrets.any() {
        return (private, 0);
    }
    let named = entries.len();
    entries.retain(|(k, _)| !secrets.holds(k));
    let mut credentials = named - entries.len();
    for (_, value) in entries.iter_mut() {
        if secrets.scalar_holds(value) {
            *value = Node::String(String::new());
            credentials += 1;
        }
    }
    (private, credentials)
}

fn clean_array(items: &mut [Node], secrets: &Secrets) -> usize {
    if !secrets.any() {
        return 0;
    }
    let mut removed = 0;
    for item in items.iter_mut() {
        if secrets.scalar_holds(item) {
            *item = Node::String(String::new());
            removed += 1;
        }
    }
    removed
}

/// Apply the secrets rule to one stored part, at any depth, in place.
/// Returns (private names removed, credentials removed).
pub(crate) fn scrub(value: &mut Node, secrets: &[&str]) -> (usize, usize) {
    let prepared = Secrets::prepared(usable(secrets));
    if !value.is_container() {
        if prepared.scalar_holds(value) {
            *value = Node::String(String::new());
            return (0, 1);
        }
        return (0, 0);
    }
    scrub_node(value, &prepared)
}

fn scrub_node(node: &mut Node, secrets: &Secrets) -> (usize, usize) {
    let (mut private, mut credentials) = (0, 0);
    let children: Vec<&mut Node> = match node {
        Node::Object(entries) => {
            let (p, c) = clean_object(entries, secrets);
            private += p;
            credentials += c;
            entries.iter_mut().map(|(_, v)| v).collect()
        }
        Node::Array(items) => {
            credentials += clean_array(items, secrets);
            items.iter_mut().collect()
        }
        _ => return (0, 0),
    };
    for child in children.into_iter().filter(|c| c.is_container()) {
        let (p, c) = scrub_node(child, secrets);
        private += p;
        credentials += c;
    }
    (private, credentials)
}

/// Remove every custom id whose id or file holds a credential. Ids and
/// files are names of things, so the private-name rule does not apply to
/// them; a credential does. Returns the ids removed.
pub(crate) fn scrub_ids(map: &mut Vec<(String, Node)>, secrets: &[&str]) -> usize {
    let usable = usable(secrets);
    if usable.is_empty() {
        return 0;
    }
    let before = map.len();
    map.retain(|(id, file)| {
        !(holds(id, &usable) || file.as_str().is_some_and(|f| holds(f, &usable)))
    });
    before - map.len()
}

/// A part of the save whose depth is counted from its own value (level 1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Workspace,
    Preferences,
    CustomIds,
    /// The drawings envelope's levels: (context,) and (context, pane).
    Context(String),
    Pane(String, String),
    Entry(Key),
}

/// What a node is in the save's tree. Content (the workspace, the
/// preferences, each drawings document) is cleaned of private names and
/// credentials; the custom ids of credentials only; the keys of the drawings
/// envelope are names of things, matched against their patterns later, but
/// an entry whose key holds a credential is removed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Root,
    Other,
    Content,
    Ids,
    Drawings,
    Context,
    Pane,
}

#[derive(Debug, Default)]
pub(super) struct Walked {
    pub(super) removed_private: usize,
    pub(super) removed_credentials: usize,
    pub(super) too_deep: HashSet<Part>,
}

struct Walker<'s, 'a> {
    secrets: &'s Secrets<'a>,
    out: Walked,
    entries: usize,
}

/// Clean the tree and count its entries in one pass. A part deeper than the
/// limit is recorded and not walked further. Errors: 413 over 1,000 entries.
pub(super) fn walk(root: &mut Node, secrets: &Secrets) -> Result<Walked, ChartSyncError> {
    let mut walker = Walker {
        secrets,
        out: Walked::default(),
        entries: 0,
    };
    walker.visit(root, 0, Role::Root, None)?;
    Ok(walker.out)
}

impl Walker<'_, '_> {
    fn visit(
        &mut self,
        node: &mut Node,
        depth: usize,
        role: Role,
        part: Option<&Part>,
    ) -> Result<(), ChartSyncError> {
        if node.len() == 0 {
            return Ok(());
        }
        self.clean(node, role)?;
        if node.len() == 0 {
            return Ok(());
        }
        if let Some(p) = part {
            if depth + 1 > limits::DEPTH {
                self.out.too_deep.insert(p.clone());
                return Ok(());
            }
        }
        match (role, node) {
            (Role::Root, Node::Object(entries)) => {
                for (key, value) in entries.iter_mut() {
                    self.visit_root_member(key, value)?;
                }
            }
            (Role::Drawings, Node::Object(entries)) => {
                for (key, value) in entries.iter_mut() {
                    if value.is_object() {
                        let context = Part::Context(key.clone());
                        self.visit(value, 0, Role::Context, Some(&context))?;
                    } else if value.is_array() {
                        self.visit(value, 0, Role::Other, None)?;
                    }
                }
            }
            (Role::Context, Node::Object(entries)) => {
                let Some(Part::Context(ctx)) = part else {
                    return Ok(());
                };
                for (key, value) in entries.iter_mut() {
                    if value.is_object() {
                        let pane = Part::Pane(ctx.clone(), key.clone());
                        self.visit(value, 0, Role::Pane, Some(&pane))?;
                    } else if value.is_array() {
                        self.visit(value, 0, Role::Other, None)?;
                    }
                }
            }
            (Role::Pane, Node::Object(entries)) => {
                let Some(Part::Pane(ctx, pane)) = part else {
                    return Ok(());
                };
                for (key, value) in entries.iter_mut().filter(|(_, v)| v.is_container()) {
                    let entry = Part::Entry((ctx.clone(), pane.clone(), key.clone()));
                    self.visit(value, 1, Role::Content, Some(&entry))?;
                }
            }
            (_, node) => {
                let child_role = if matches!(role, Role::Content | Role::Ids) {
                    Role::Content
                } else {
                    Role::Other
                };
                let child_depth = if part.is_some() { depth + 1 } else { 0 };
                let children: Vec<&mut Node> = match node {
                    Node::Object(entries) => entries.iter_mut().map(|(_, v)| v).collect(),
                    Node::Array(items) => items.iter_mut().collect(),
                    _ => Vec::new(),
                };
                for child in children.into_iter().filter(|c| c.is_container()) {
                    self.visit(child, child_depth, child_role, part)?;
                }
            }
        }
        Ok(())
    }

    fn visit_root_member(&mut self, key: &str, value: &mut Node) -> Result<(), ChartSyncError> {
        if !value.is_container() {
            return Ok(());
        }
        match key {
            "workspace" => self.visit(value, 1, Role::Content, Some(&Part::Workspace)),
            "preferences" => self.visit(value, 1, Role::Content, Some(&Part::Preferences)),
            "custom_ids" => {
                let role = if value.is_object() {
                    Role::Ids
                } else {
                    Role::Other
                };
                self.visit(value, 1, role, Some(&Part::CustomIds))
            }
            "drawings" if value.is_object() => self.visit(value, 0, Role::Drawings, None),
            _ => self.visit(value, 0, Role::Other, None),
        }
    }

    /// The cleaning a node's role calls for, and the entry count.
    fn clean(&mut self, node: &mut Node, role: Role) -> Result<(), ChartSyncError> {
        match (node, role) {
            (Node::Object(entries), Role::Content) => {
                let (p, c) = clean_object(entries, self.secrets);
                self.out.removed_private += p;
                self.out.removed_credentials += c;
            }
            (Node::Object(entries), Role::Ids) if self.secrets.any() => {
                self.out.removed_credentials += scrub_ids(entries, &self.secrets.all);
            }
            (Node::Object(entries), Role::Drawings | Role::Context | Role::Pane) => {
                if self.secrets.any() {
                    let before = entries.len();
                    entries.retain(|(k, _)| !self.secrets.holds(k));
                    self.out.removed_credentials += before - entries.len();
                }
                if role == Role::Pane {
                    self.entries += entries.len();
                    if self.entries > limits::ENTRIES {
                        return Err(ChartSyncError::too_large());
                    }
                }
            }
            (Node::Array(items), Role::Content) => {
                self.out.removed_credentials += clean_array(items, self.secrets);
            }
            _ => {}
        }
        Ok(())
    }
}
