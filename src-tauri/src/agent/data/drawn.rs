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
//!   sites it cites. A dashboard's cards are named, not written out.
//!
//! Nothing is read again: the figures are those of the stored answer.

use super::shapes::rows::table_spec;
use super::table::{read_table, Named};
use super::text::{cell, markdown, markdown_of_view, rows_each, table, Spec, TextTable};
use super::times::ist;
use crate::agent::contract::viz::{DATA_VIEW_KIND, SNAPSHOT_KIND};
use crate::agent::indicators::json::Json;
use crate::agent::openui::written::written;
use serde_json::Value;
use url::Url;

/// The label of figures the model wrote and named no page for, as the view
/// has it.
const TYPED: &str = "Numbers typed by the assistant";
/// What names the parts a report leaves to the view, and how many it names.
const ONLY_IN_VIEW: &str = "Only in the view in OpenAlgo";
const NAMED_PARTS: usize = 8;

/// The Markdown of every stored frame that holds figures.
pub fn tables_drawn(frames: &[Value]) -> Vec<String> {
    frames.iter().filter_map(of_frame).collect()
}

fn of_frame(frame: &Value) -> Option<String> {
    if frame["type"] == "ui" {
        let pages = frame["pages"].as_array();
        let pages = pages.into_iter().flatten().filter_map(Value::as_str);
        return of_written(frame["content"].as_str()?, pages);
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
fn of_written<'a>(program: &str, pages: impl Iterator<Item = &'a str>) -> Option<String> {
    let view = written(program);
    let closing: Vec<String> = only_in_view(&view.only_in_view).into_iter().collect();
    if view.tables.is_empty() {
        return (!closing.is_empty()).then(|| markdown("", &[], &[], &closing));
    }
    let each = rows_each(view.tables.len());
    let tables = view.tables.iter().map(|spec| table(spec, each, ""));
    let tables: Vec<TextTable> = tables.collect();
    let told = markdown(&view.title, &[], &tables, &closing);
    Some(format!("{}:\n\n{}", provenance(pages), told))
}

fn only_in_view(names: &[String]) -> Option<String> {
    let more = match names.len().saturating_sub(NAMED_PARTS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let named: Vec<&str> = names.iter().take(NAMED_PARTS).map(String::as_str).collect();
    (!named.is_empty()).then(|| format!("{ONLY_IN_VIEW}: {}{more}.", named.join(", ")))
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
