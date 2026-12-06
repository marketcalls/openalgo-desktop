//! The one scope catalogue for device sign-in, and the two clients that may
//! sign in (web `utils/device_auth/scopes.py` and `clients.py`).
//!
//! It drives the token endpoint, the `/api/v1` gate, the feed, the approval
//! page and the Connected devices page; the pages render their checkboxes
//! from it, never from a list of their own.
//!
//! The clients are the web's two, `openalgo-mobile` and `openalgo-tv`
//! (maintainer, 2026-12-06: 1.0.11 is tested with either app).
//!
//! Desktop differences (`docs/mobile.md`, design revision): no `write:charts` (the web keeps
//! it reserved; Desktop's `scopes_reserved` is empty); `read:charts` is
//! grantable only while chart sync serves devices ([`super::charts::offered`]),
//! and its description names this computer instead of the web.

use super::settings::DeviceSettings;
use std::collections::BTreeSet;

/// What a device may be allowed to do. The order is the catalogue's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    ReadMarket,
    ReadAccount,
    WriteOrders,
    ReadCharts,
}

impl Scope {
    /// Every scope, in catalogue order.
    pub const ALL: [Scope; 4] = [
        Scope::ReadMarket,
        Scope::ReadAccount,
        Scope::WriteOrders,
        Scope::ReadCharts,
    ];

    /// The OAuth scope string.
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::ReadMarket => "read:market",
            Scope::ReadAccount => "read:account",
            Scope::WriteOrders => "write:orders",
            Scope::ReadCharts => "read:charts",
        }
    }

    /// The scope with this exact name.
    pub fn parse(name: &str) -> Option<Scope> {
        Scope::ALL.into_iter().find(|s| s.as_str() == name)
    }

    /// What the approval page calls it.
    pub fn label(self) -> &'static str {
        match self {
            Scope::ReadMarket => "Market data",
            Scope::ReadAccount => "Account",
            Scope::WriteOrders => "Trading",
            Scope::ReadCharts => "Charts",
        }
    }

    /// One sentence for the trader under the label (the web's, except
    /// Charts, which names this computer).
    pub fn description(self) -> &'static str {
        match self {
            Scope::ReadMarket => {
                "Quotes, depth, history, option chains and Greeks, symbol search, \
                 expiries, holidays and timings, research tools, and the live market feed."
            }
            Scope::ReadAccount => {
                "Orders, trades, positions, holdings, funds, margin, analyzer status, \
                 strategy runs, and live order updates."
            }
            Scope::WriteOrders => {
                "Place, modify and cancel orders, close positions, GTT orders, and \
                 start, stop and close strategies."
            }
            Scope::ReadCharts => {
                "Reading your chart layouts, indicators and their settings, drawings, \
                 OpenScript studies and watchlists. Custom JavaScript indicators stay on \
                 this computer."
            }
        }
    }

    /// Whether the approval page ticks it on load. Trading never: it needs
    /// the trader's own tick.
    pub fn default_ticked(self) -> bool {
        self != Scope::WriteOrders
    }
}

/// Whether `scope` may be placed in a token on this server now: Trading
/// only while "Allow devices to trade" is on, Charts only while chart sync
/// serves devices.
pub fn grantable(scope: Scope, settings: &DeviceSettings) -> bool {
    match scope {
        Scope::WriteOrders => settings.write_enabled,
        Scope::ReadCharts => super::charts::offered(),
        Scope::ReadMarket | Scope::ReadAccount => true,
    }
}

/// The scopes a device may be granted now, in catalogue order
/// (discovery's `scopes_supported`).
pub fn grantable_now(settings: &DeviceSettings) -> Vec<Scope> {
    Scope::ALL
        .into_iter()
        .filter(|s| grantable(*s, settings))
        .collect()
}

/// A requested scope that is unknown or not grantable on this server now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidScope(pub String);

/// Parse a space-delimited `scope` parameter (web `parse_requested`).
///
/// `raw` naming nothing gives the client's `defaults` that are grantable
/// now (Trading with writes off is dropped, not refused). A named scope
/// that is unknown or not grantable now refuses the whole request. The
/// result is deduplicated, in catalogue order.
pub fn parse_requested(
    raw: Option<&str>,
    defaults: &[Scope],
    settings: &DeviceSettings,
) -> Result<Vec<Scope>, InvalidScope> {
    let names: Vec<&str> = raw
        .unwrap_or("")
        .split(' ')
        .filter(|n| !n.is_empty())
        .collect();
    if names.is_empty() {
        return Ok(sort_scopes(
            defaults.iter().copied().filter(|s| grantable(*s, settings)),
        ));
    }
    let mut scopes = Vec::with_capacity(names.len());
    for name in names {
        match Scope::parse(name) {
            Some(s) if grantable(s, settings) => scopes.push(s),
            _ => return Err(InvalidScope(name.to_string())),
        }
    }
    Ok(sort_scopes(scopes))
}

/// Deduplicated, in catalogue order.
pub fn sort_scopes(scopes: impl IntoIterator<Item = Scope>) -> Vec<Scope> {
    scopes
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The space-separated form stored and sent (`"read:market read:account"`).
pub fn scope_text(scopes: &[Scope]) -> String {
    scopes
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The known scopes of a stored text, in catalogue order; unknown names
/// are dropped.
pub fn scopes_of_text(text: &str) -> Vec<Scope> {
    sort_scopes(text.split_whitespace().filter_map(Scope::parse))
}

/// A first-party app that may sign in with a code. A public client: anyone
/// can send its id, so the approval page says "This request says it is
/// OpenAlgo Mobile"; the approval rules protect the trader, not the id.
#[derive(Debug, PartialEq, Eq)]
pub struct Client {
    pub client_id: &'static str,
    pub display_name: &'static str,
    pub default_scopes: &'static [Scope],
}

/// OpenAlgo Mobile.
pub const MOBILE: Client = Client {
    client_id: "openalgo-mobile",
    display_name: "OpenAlgo Mobile",
    default_scopes: &Scope::ALL,
};

/// OpenAlgo TV: it asks for no trading unless it names it.
pub const TV: Client = Client {
    client_id: "openalgo-tv",
    display_name: "OpenAlgo TV",
    default_scopes: &[Scope::ReadMarket, Scope::ReadAccount, Scope::ReadCharts],
};

/// Every first-party client, in the order discovery lists them.
pub const CLIENTS: [&Client; 2] = [&MOBILE, &TV];

/// The client with this id.
pub fn client(client_id: &str) -> Option<&'static Client> {
    CLIENTS.into_iter().find(|c| c.client_id == client_id)
}

/// Longest device name kept.
pub const DEVICE_NAME_MAX: usize = 40;

/// The device's own name for itself, made safe to show (web
/// `clean_device_name`): spaces trimmed, at most 40 characters; a name with
/// any character outside ASCII letters, digits, space and `-_.()'` (a
/// lookalike letter, an emoji, a control character), or an empty one,
/// becomes the client's display name. Always shown as the device's own
/// words, never as a verified fact.
pub fn clean_device_name(raw: Option<&str>, client: &Client) -> String {
    let Some(raw) = raw else {
        return client.display_name.to_string();
    };
    let name = raw.trim_matches(' ');
    let allowed = |c: char| c.is_ascii_alphanumeric() || " -_.()'".contains(c);
    if name.is_empty() || !name.chars().all(allowed) {
        return client.display_name.to_string();
    }
    let capped = name[..name.len().min(DEVICE_NAME_MAX)].trim_end_matches(' ');
    if capped.is_empty() {
        client.display_name.to_string()
    } else {
        capped.to_string()
    }
}

#[cfg(test)]
mod tests;
