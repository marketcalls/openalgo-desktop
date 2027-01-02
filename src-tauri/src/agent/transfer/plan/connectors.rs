//! Which of a file's connectors are added, which are the trader's own, and
//! which cannot come.
//!
//! SECURITY: a connector here holds the trader's address and key, so a bot
//! of a file is lent one only when the trader ticked it on the review, which
//! names it and where it points. One that is added is off, with no key and
//! no test.

use super::Here;
use crate::agent::mcp::address::{checked, OwnServer};
use crate::agent::mcp::imported::{Imported, Told};
use crate::agent::mcp::modules;
use crate::agent::mcp::registry::Source;
use crate::agent::mcp::store::{keys_beside, Row, MAX_CUSTOM};
use crate::agent::transfer::address::{brought, portable};
use crate::agent::transfer::package::Connector;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use url::Url;

/// One of the trader's connectors that a connector of the file is.
#[derive(Debug, Clone)]
struct Offer {
    /// Its key in the file.
    key: String,
    title: String,
    host: String,
    taken: bool,
}

/// What comes of the file's connectors.
#[derive(Debug, Default)]
pub struct Connectors {
    pub added: Vec<Imported>,
    offers: Vec<Offer>,
    /// For each connector of the file that a new bot may be given, its key
    /// here: one the import adds, or one of the trader's that was ticked.
    pub keys: BTreeMap<String, String>,
}

impl Connectors {
    pub fn to_json(&self) -> Value {
        let offers = self.offers.iter().map(|offer| {
            json!({
                "key": offer.key,
                "title": offer.title,
                "host": offer.host,
                "taken": offer.taken,
            })
        });
        json!({
            "added": self.added.iter().map(|c| &c.title).collect::<Vec<_>>(),
            "offered": offers.collect::<Vec<_>>(),
        })
    }
}

/// One of the trader's as it is looked for.
struct Known<'a> {
    row: &'a Row,
    /// Its address as a file would hold it.
    place: String,
}

fn place(url: &str, here: &Here<'_>) -> String {
    let address = portable(url, here.masker);
    address.url.trim_end_matches('/').to_lowercase()
}

fn folded(title: &str) -> String {
    title.trim().to_lowercase()
}

/// The trader's connector that `connector` is: at its host, the one of its
/// key or title; and when the file holds its whole address, the first there.
fn known<'a>(
    connector: &Connector,
    url: &str,
    rows: &[Known<'a>],
    here: &Here<'_>,
) -> Option<&'a Row> {
    let place = place(url, here);
    if place.is_empty() {
        return None;
    }
    let at: Vec<&Known<'_>> = rows.iter().filter(|known| known.place == place).collect();
    let title = folded(&connector.title);
    let named = at.iter().find(|known| {
        let same_title = !title.is_empty() && folded(&known.row.title) == title;
        known.row.key == connector.key || same_title
    });
    let whole = !connector.address_hidden;
    let found = named.or_else(|| at.first().filter(|_| whole))?;
    Some(found.row)
}

/// What the page calls a connector of the file.
fn called(connector: &Connector) -> &str {
    match connector.title.is_empty() {
        true => &connector.key,
        false => &connector.title,
    }
}

/// Plans the connectors one after the other.
struct Planner<'a> {
    here: &'a Here<'a>,
    own: OwnServer,
    ticked: &'a BTreeMap<String, bool>,
    customs: Vec<Known<'a>>,
    /// The keys there are, those of the connectors added so far among them.
    taken: Vec<String>,
    plan: Connectors,
    said: &'a mut Vec<String>,
}

/// Plan the file's connectors beside `rows`, the ones there are; what cannot
/// come is `said`.
pub fn planned(
    listed: &[Connector],
    rows: &[Row],
    ticked: &BTreeMap<String, bool>,
    here: &Here<'_>,
    said: &mut Vec<String>,
) -> Connectors {
    let customs = rows.iter().filter(|row| row.source == Source::Custom);
    let customs = customs.map(|row| Known {
        row,
        place: place(&row.url, here),
    });
    let mut planner = Planner {
        here,
        own: OwnServer::of(here.app),
        ticked,
        customs: customs.collect(),
        taken: keys_beside(rows),
        plan: Connectors::default(),
        said,
    };
    for connector in listed {
        match connector.custom {
            true => planner.custom(connector),
            false => planner.shipped(connector),
        }
    }
    planner.plan
}

impl Planner<'_> {
    /// Offer the connector here under `key` for the file's.
    fn offer(&mut self, connector: &Connector, key: &str, title: &str, url: &str) {
        let taken = self.ticked.get(&connector.key) == Some(&true);
        if taken {
            let keys = &mut self.plan.keys;
            keys.insert(connector.key.clone(), key.to_string());
        }
        let url = Url::parse(url).ok();
        let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
        self.plan.offers.push(Offer {
            key: connector.key.clone(),
            title: title.to_string(),
            host: host.to_string(),
            taken,
        });
    }

    /// One that comes with a module.
    fn shipped(&mut self, connector: &Connector) {
        match modules::server(&connector.key) {
            Some((_, server)) => self.offer(connector, &server.key, &server.title, &server.url),
            None => self.said.push(format!(
                "The connector {} comes with a module this OpenAlgo does not have, so it was left out.",
                called(connector)
            )),
        }
    }

    /// One the trader added there.
    fn custom(&mut self, connector: &Connector) {
        let address = brought(&connector.url, self.here.masker);
        if let Some(row) = known(connector, &address.url, &self.customs, self.here) {
            return self.offer(connector, &row.key, &row.title, &row.url);
        }
        let most = usize::try_from(MAX_CUSTOM).unwrap_or(0);
        let full = self.customs.len() + self.plan.added.len() >= most;
        let usable = checked(Some(&address.url), &self.own).ok();
        let Some(url) = usable.filter(|url| url.scheme() == "https" && !full) else {
            let why = match full {
                true => format!("you have {} already.", MAX_CUSTOM),
                false => "its address cannot be used here.".to_string(),
            };
            let name = called(connector);
            self.said
                .push(format!("The connector {} was left out: {}", name, why));
            return;
        };
        let told = Told {
            title: called(connector),
            description: &connector.description,
            use_for: &connector.use_for,
            signs_in: connector.signs_in,
        };
        let added = Imported::of(&told, url.into(), &self.taken);
        if connector.address_hidden || address.hidden {
            self.said.push(format!(
                "The connector {} comes off, its address missing its values: give it the real address before you test it.",
                added.title
            ));
        }
        self.taken.push(added.key.clone());
        let keys = &mut self.plan.keys;
        keys.insert(connector.key.clone(), added.key.clone());
        self.plan.added.push(added);
    }
}
