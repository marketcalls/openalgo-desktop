//! The tables of what an answer drew, as Markdown, in the order they were
//! drawn (the web's `data_text.tables_drawn`): a report is text in another
//! chat and in the trader's alert channels, which draw no card and no view.
//!
//! - A view of `show_data` gives its table.
//! - A data tool's card gives the rows its read answered; a book its price,
//!   its totals and both sides. Its title says when it was read, and that it
//!   was read in analyzer mode, as the card does.
//! - A view the model wrote gives the `Table` and `Chart` rows written out in
//!   it ([`crate::agent::openui::written`]), labelled as typed or with the
//!   sites it cites. A dashboard gives what its cards show
//!   ([`super::dashboard`]), and names what only the view shows.
//!
//! Nothing is read again: the figures are those of the stored answer.

use super::dashboard::{CardTable, DashboardText};
use super::shapes::rows::table_spec;
use super::table::{read_table, Named};
use super::text::{cell, markdown, markdown_of_view, rows_each, table, Spec, TextTable};
use super::times::ist;
use crate::agent::contract::viz::{DATA_VIEW_KIND, SNAPSHOT_KIND};
use crate::agent::indicators::json::Json;
use crate::agent::openui::written::{written, View, Written};
use crate::agent::redact::redact_text;
use indexmap::IndexMap;
use serde_json::Value;
use url::Url;

/// The label of figures the model wrote and named no page for, as the view
/// has it.
const TYPED: &str = "Numbers typed by the assistant";
/// What names the parts a report leaves to the view, and how many it names.
const ONLY_IN_VIEW: &str = "Only in the view in OpenAlgo";
const NAMED_PARTS: usize = 8;
const NAME_CHARS: usize = 100;
/// How long the tables of one dashboard are together. What goes past it is
/// named as only in the view, so a long dashboard is never left out whole.
const DASHBOARD_CHARS: usize = 5_000;

/// The Markdown of every stored frame that holds figures.
pub fn tables_drawn(frames: &[Value]) -> Vec<String> {
    frames.iter().filter_map(of_frame).collect()
}

fn of_frame(frame: &Value) -> Option<String> {
    if frame["type"] == "ui" {
        let pages = frame["pages"].as_array();
        let pages = pages.into_iter().flatten().filter_map(Value::as_str);
        return match written(frame["content"].as_str()?) {
            Written::View(view) => of_view(&view, pages),
            Written::Dashboard(dashboard) => of_dashboard(&dashboard, pages),
        };
    }
    let (spec, title) = (frame["spec"].as_object()?, frame["title"].as_str());
    let title = title.unwrap_or_default();
    match frame["kind"].as_str()? {
        DATA_VIEW_KIND => Some(markdown_of_view(spec, title)).filter(|text| !text.is_empty()),
        SNAPSHOT_KIND => of_card(spec, &card_title(spec, title)),
        _ => None,
    }
}

/// A card's title with what its header and its foot add.
fn card_title(spec: &Spec, title: &str) -> String {
    let analyzer = spec.get("mode").is_some_and(|mode| mode == "analyze");
    let read_at = spec.get("as_of").and_then(Value::as_f64);
    let read_at = read_at.map(|at| ist(at).format("snapshot %d %b %Y %H:%M IST").to_string());
    let parts = [
        (!title.is_empty()).then(|| title.to_string()),
        analyzer.then(|| "Analyzer".to_string()),
        read_at,
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// The columns a card's table starts with; a stored card keeps no order of
/// its own, so the others follow by name.
fn leading(read: &str) -> &'static [&'static str] {
    match read {
        "orderbook" => &[
            "symbol",
            "exchange",
            "action",
            "quantity",
            "price",
            "trigger_price",
            "pricetype",
            "product",
            "order_status",
        ],
        "depth" => &["price", "quantity"],
        _ => &[
            "symbol",
            "exchange",
            "product",
            "quantity",
            "average_price",
            "ltp",
            "pnl",
            "pnlpercent",
        ],
    }
}

/// `value` with the fields of its records in the order a table shows them.
fn in_order(value: &Value, first: &[&str]) -> Json {
    match value {
        Value::Array(items) => Json::Arr(items.iter().map(|v| in_order(v, first)).collect()),
        Value::Object(fields) => {
            let place = |key: &str| first.iter().position(|k| *k == key);
            let mut fields: Vec<(&String, &Value)> = fields.iter().collect();
            fields.sort_by_key(|(key, _)| place(key).unwrap_or(first.len()));
            Json::obj(
                fields
                    .into_iter()
                    .map(|(k, v)| (k.clone(), in_order(v, first))),
            )
        }
        other => Json::from_value(other),
    }
}

/// The rows of a read as the table a view would draw of them.
fn rows_of(data: &Value, read: &str, name: &str) -> Option<Spec> {
    let table = read_table(&in_order(data, leading(read)), &[])?;
    let named = Named {
        name: name.into(),
        table,
        currency: None,
        exchange: None,
    };
    (!named.table.rows.is_empty()).then(|| table_spec(&[named]))
}

fn of_card(spec: &Spec, title: &str) -> Option<String> {
    let (read, data) = (spec.get("read")?.as_str()?, spec.get("data")?);
    if read == "depth" {
        return of_book(&data["depth"], title);
    }
    let rows = rows_of(data, read, title)?;
    let view = Spec::from_iter([("table".to_string(), Value::Object(rows))]);
    Some(markdown_of_view(&view, title))
}

/// A book: its last price and totals, then its bids and its asks.
fn of_book(book: &Value, title: &str) -> Option<String> {
    let figures = [
        ("LTP", "ltp"),
        ("total buy quantity", "totalbuyqty"),
        ("total sell quantity", "totalsellqty"),
    ];
    let mut line: Vec<String> = figures
        .iter()
        .filter(|(_, key)| book[key].is_number())
        .map(|(name, key)| format!("{name} {}", cell(&Json::from_value(&book[key]))))
        .collect();
    let sides = [("Bids", "bids"), ("Asks", "asks")];
    let sides = sides.map(|(name, key)| (name, rows_of(&book[key], "depth", name)));
    let each = rows_each(sides.iter().filter(|(_, rows)| rows.is_some()).count());
    let mut tables: Vec<TextTable> = Vec::new();
    let has_figures = !line.is_empty();
    for (name, rows) in &sides {
        match rows {
            Some(rows) => tables.push(table(rows, each, name)),
            None => line.push(format!("no {}", name.to_lowercase())),
        }
    }
    (has_figures || !tables.is_empty()).then(|| markdown(title, &[line.join("; ")], &tables, &[]))
}

/// The figures a view writes out. Where they came from stands first: a
/// channel cuts a long report at its end.
fn of_view<'a>(view: &View, pages: impl Iterator<Item = &'a str>) -> Option<String> {
    let each = rows_each(view.tables.len());
    let tables = view.tables.iter().map(|spec| table(spec, each, ""));
    let tables: Vec<TextTable> = tables.collect();
    let told = || markdown(&view.title, &[], &tables, &[]);
    (!tables.is_empty()).then(|| format!("{}:\n\n{}", provenance(pages), told()))
}

/// The figures the cards of a dashboard show, and what only the view does.
fn of_dashboard<'a>(
    dashboard: &DashboardText,
    pages: impl Iterator<Item = &'a str>,
) -> Option<String> {
    let (tables, told, left_out) = fitting(&dashboard.tables);
    let names = dashboard.only_in_view(&told, &left_out);
    let closing: Vec<String> = only_in_view(&names).into_iter().collect();
    if tables.is_empty() {
        return (!closing.is_empty()).then(|| markdown("", &[], &[], &closing));
    }
    let told = markdown("", &[], &tables, &closing);
    Some(format!("{}:\n\n{}", provenance(pages), told))
}

type Cards<'a> = Vec<&'a CardTable>;

/// The tables a report has room for, each under its card's title; then the
/// cards these are of, and the others. None is cut: half a row would show half
/// a figure.
fn fitting(cards: &[CardTable]) -> (Vec<TextTable>, Cards<'_>, Cards<'_>) {
    let each = rows_each(cards.len());
    let (mut tables, mut told, mut left_out) = (Vec::new(), Cards::new(), Cards::new());
    let mut room = DASHBOARD_CHARS;
    for card in cards {
        let above = told.last().map(|above| &above.heading);
        let is_under = card.goes_on && above == Some(&card.heading);
        let heading: &str = if is_under { "" } else { &card.heading };
        let one = table(&card.spec, each, heading);
        let long = markdown("", &[], std::slice::from_ref(&one), &[]);
        let Some(left) = room.checked_sub(long.chars().count()) else {
            left_out.push(card);
            continue;
        };
        room = left;
        tables.push(one);
        told.push(card);
    }
    (tables, told, left_out)
}

/// The line that names what only the view shows: `names`, each with whether
/// the rest of that card is told.
fn only_in_view(names: &IndexMap<&str, bool>) -> Option<String> {
    let more = match names.len().saturating_sub(NAMED_PARTS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let named = names.iter().take(NAMED_PARTS).map(|(name, is_told)| {
        let of = if *is_told { "part of " } else { "" };
        of.to_string() + &short_name(name)
    });
    let named: Vec<String> = named.collect();
    (!named.is_empty()).then(|| format!("{ONLY_IN_VIEW}: {}{more}.", named.join(", ")))
}

/// A name as that line has it. Its keys are masked before it is cut, since
/// half a key is no longer known as one.
fn short_name(name: &str) -> String {
    let name = redact_text(name);
    match name.char_indices().nth(NAME_CHARS) {
        Some((end, _)) => format!("{}...", &name[..end]),
        None => name,
    }
}

/// Where a view's own figures came from, as the view labels them.
fn provenance<'a>(pages: impl Iterator<Item = &'a str>) -> String {
    let mut sites: Vec<String> = Vec::new();
    for site in pages.filter_map(site) {
        if !sites.contains(&site) {
            sites.push(site);
        }
    }
    if sites.is_empty() {
        return TYPED.into();
    }
    format!("From the web ({})", sites.join(", "))
}

fn site(page: &str) -> Option<String> {
    let url = Url::parse(page).ok()?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_string())
}

#[cfg(test)]
mod tests;
