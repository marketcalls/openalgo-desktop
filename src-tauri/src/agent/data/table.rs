//! A read's answer as a table: its rows, its columns and what each column
//! holds (the web's `data_table.py`).
//!
//! The rows are the longest list of records in the answer, at most two
//! levels down. Each record is flattened into cells, and a column is text,
//! a figure or a time.

use super::keys::{heading, last_word_is};
use super::times::{looks_iso, seconds_of};
use crate::agent::indicators::json::Json;
use crate::agent::tools::values::{float_repr, Pattern};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Columns a table reads; an option chain with its Greeks has 41. A column
/// a view names is read past it.
pub const MAX_COLUMNS: usize = 48;
pub const MAX_ROWS: usize = 500;

const TIME_KEYS: &[&str] = &[
    "time",
    "timestamp",
    "date",
    "datetime",
    "ts",
    "day",
    "month",
    "period",
    "quarter",
];
/// Columns whose digits name a thing rather than count one: an order id, a
/// token, a scrip code or a BSE symbol stay text.
const NAMES_A_THING: &[&str] = &[
    "id",
    "orderid",
    "tradeid",
    "token",
    "code",
    "isin",
    "symbol",
    "tradingsymbol",
    "scrip",
];
/// Brokers send many figures as text ("342.50"); such a column is read as
/// figures.
static FIGURE_TEXT: Pattern = Pattern::new(r"^[+-]?\d+(?:\.\d+)?$");
/// What an Indian broker's read is in, unless it says otherwise.
const RUPEES: &str = "INR";
/// The exchange whose money is not in rupees (Delta Exchange).
const NOT_RUPEES: &str = "CRYPTO";
/// OpenAlgo's reads of a broker, whose money is in rupees unless they say
/// otherwise.
const BROKER_READS: &[&str] = &[
    "get_funds",
    "get_positions",
    "get_holdings",
    "get_orderbook",
    "get_tradebook",
    "get_open_position",
    "get_order_status",
    "get_quote",
    "get_quotes",
    "get_depth",
    "get_history",
    "get_option_chain",
    "get_option_greeks",
    "get_synthetic_future",
    "scan_symbols",
    "compute_indicator",
    "compute_indicators_batch",
    "run_backtest",
];

/// What a column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Number,
    Time,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// Its key in the rows.
    pub key: String,
    /// The key as a trader reads it.
    pub label: String,
    pub kind: Kind,
}

/// A read as rows of cells, one cell per column.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Json>>,
    /// Rows the read held past [`MAX_ROWS`].
    pub dropped: usize,
    /// What the read itself left out, in words.
    pub cut: Option<String>,
    /// The columns past [`MAX_COLUMNS`], whose cells are not read.
    pub hidden: Vec<Column>,
}

/// One read's table, the name its line or row is shown under, and what its
/// money is in.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub name: String,
    pub table: Table,
    /// The three-letter code its money is in; none when the read does not
    /// say.
    pub currency: Option<String>,
    /// The exchange its figures trade on, whose session says whether the
    /// last period still runs.
    pub exchange: Option<String>,
}

impl Table {
    pub fn index(&self, key: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.key == key)
    }

    /// The cells of column `at`, one a row.
    pub fn cells(&self, at: usize) -> impl Iterator<Item = &Json> {
        self.rows.iter().filter_map(move |row| row.get(at))
    }

    /// The figures of column `at`, none where a row has none.
    pub fn figures(&self, at: usize) -> Vec<Option<f64>> {
        self.cells(at).map(number).collect()
    }

    /// What this table lacks of the whole read, in words.
    pub fn left_out(&self) -> Option<String> {
        if self.cut.is_some() {
            return self.cut.clone();
        }
        (self.dropped > 0).then(|| {
            format!(
                "it holds {} rows and the view reads its first {}",
                self.rows.len() + self.dropped,
                self.rows.len()
            )
        })
    }
}

/// A cell's figure; a text, a flag and a missing value have none.
pub fn number(cell: &Json) -> Option<f64> {
    match cell {
        Json::Int(n) => Some(*n as f64),
        Json::Num(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

/// Whether a cell holds something.
pub fn present(cell: &Json) -> bool {
    !matches!(cell, Json::Null) && *cell != Json::Str(String::new())
}

/// A scalar cell as text, a whole number without its decimal point.
pub fn cell_text(cell: &Json) -> String {
    match cell {
        Json::Str(text) => text.clone(),
        Json::Int(n) => n.to_string(),
        Json::Num(n) if n.fract() == 0.0 => format!("{n:.0}"),
        Json::Num(n) => float_repr(*n),
        Json::Bool(true) => "True".into(),
        Json::Bool(false) => "False".into(),
        _ => String::new(),
    }
}

fn is_figure_text(cell: &Json) -> bool {
    matches!(cell, Json::Str(text) if FIGURE_TEXT.is_match(text))
}

/// What a column of `cells` under `key` holds.
pub fn kind_of(key: &str, cells: &[&Json]) -> Kind {
    let held: Vec<&Json> = cells.iter().copied().filter(|c| present(c)).collect();
    if held.is_empty() {
        return Kind::Text;
    }
    let key = key.to_lowercase();
    if TIME_KEYS.contains(&key.as_str()) && held.iter().all(|c| seconds_of(c).is_some()) {
        return Kind::Time;
    }
    if held.iter().all(|c| number(c).is_some()) {
        return Kind::Number;
    }
    if !last_word_is(&key, NAMES_A_THING)
        && held
            .iter()
            .all(|c| number(c).is_some() || is_figure_text(c))
    {
        return Kind::Number;
    }
    if held
        .iter()
        .all(|c| matches!(c, Json::Str(text) if looks_iso(text)))
    {
        return Kind::Time;
    }
    Kind::Text
}

/// A record: its keys and values in their order.
type Record = Vec<(String, Json)>;

/// Records sent as names once and rows of cells, as a connector pages them.
fn named_records(value: &Json) -> Option<Vec<Record>> {
    let (Some(Json::Arr(names)), Some(Json::Arr(rows))) = (value.get("columns"), value.get("rows"))
    else {
        return None;
    };
    let names: Vec<&String> = names
        .iter()
        .map(|n| match n {
            Json::Str(name) => Some(name),
            _ => None,
        })
        .collect::<Option<_>>()?;
    if rows.is_empty() {
        return None;
    }
    rows.iter()
        .map(|row| match row {
            Json::Arr(cells) if cells.len() == names.len() => Some(
                names
                    .iter()
                    .map(|name| (*name).clone())
                    .zip(cells.iter().cloned())
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// The longest list of records in `payload`, searched two levels down.
fn rows_in(payload: &Json, depth: usize) -> Option<Vec<Record>> {
    if let Some(named) = named_records(payload) {
        return Some(named);
    }
    match payload {
        Json::Arr(items) if !items.is_empty() => items
            .iter()
            .map(|item| match item {
                Json::Obj(pairs) => Some(pairs.clone()),
                _ => None,
            })
            .collect(),
        Json::Obj(pairs) if depth <= 2 => {
            let mut best: Option<Vec<Record>> = None;
            for (_, value) in pairs {
                let found = rows_in(value, depth + 1);
                if found.as_ref().map_or(0, Vec::len) > best.as_ref().map_or(0, Vec::len) {
                    best = found;
                }
            }
            best
        }
        _ => None,
    }
}

/// Each scalar of a record, with the nested record it sits in.
fn scalars(record: &Record) -> Vec<(&str, Option<&str>, &Json)> {
    let scalar = |value: &Json| !matches!(value, Json::Arr(_) | Json::Obj(_));
    let mut out = Vec::with_capacity(record.len());
    for (key, value) in record {
        match value {
            Json::Obj(inner) => out.extend(
                inner
                    .iter()
                    .filter(|(_, cell)| scalar(cell))
                    .map(|(name, cell)| (name.as_str(), Some(key.as_str()), cell)),
            ),
            other if scalar(other) => out.push((key.as_str(), None, other)),
            _ => {}
        }
    }
    out
}

/// Names that sit in two places of a record, such as the `ltp` of an option
/// chain's CE and PE.
fn clashing(records: &[Record]) -> HashSet<String> {
    let mut home: HashMap<&str, Option<&str>> = HashMap::new();
    let mut clashes = HashSet::new();
    for record in records {
        for (name, parent, _) in scalars(record) {
            if *home.entry(name).or_insert(parent) != parent {
                clashes.insert(name.to_string());
            }
        }
    }
    clashes
}

/// A record's scalars with one level of nested record beside them. A nested
/// name that clashes is written with its parent's, so both sides of an
/// option chain keep their `ltp`.
fn flat(record: &Record, clashing: &HashSet<String>) -> IndexMap<String, Json> {
    let mut out = IndexMap::new();
    for (name, parent, cell) in scalars(record) {
        let key = match parent {
            Some(parent) if clashing.contains(name) => format!("{parent}_{name}"),
            _ => name.to_string(),
        };
        out.entry(key).or_insert_with(|| cell.clone());
    }
    out
}

/// `payload` as a table; none when it holds no record and no figure. `keep`
/// names columns a view reads even past [`MAX_COLUMNS`].
pub fn read_table(payload: &Json, keep: &[String]) -> Option<Table> {
    if number(payload).is_some() {
        return Some(Table {
            columns: vec![Column {
                key: "value".into(),
                label: "Value".into(),
                kind: Kind::Number,
            }],
            rows: vec![vec![payload.clone()]],
            ..Table::default()
        });
    }
    let mut records = match (rows_in(payload, 0), payload) {
        (Some(records), _) => records,
        (None, Json::Obj(pairs)) => vec![pairs.clone()],
        _ => return None,
    };
    let dropped = records.len().saturating_sub(MAX_ROWS);
    records.truncate(MAX_ROWS);
    let clashing = clashing(&records);
    let flat: Vec<IndexMap<String, Json>> = records.iter().map(|r| flat(r, &clashing)).collect();
    let keys: IndexSet<&String> = flat.iter().flat_map(|r| r.keys()).collect();
    let (read, hidden): (Vec<_>, Vec<_>) = keys
        .into_iter()
        .enumerate()
        .partition(|(at, key)| *at < MAX_COLUMNS || keep.contains(key));
    if read.is_empty() {
        return None;
    }
    let describe = |all: Vec<(usize, &String)>| -> Vec<Column> {
        all.into_iter().map(|(_, key)| column(key, &flat)).collect()
    };
    let (columns, hidden) = (describe(read), describe(hidden));
    let rows = flat
        .iter()
        .map(|record| columns.iter().map(|c| cell_of(record, c)).collect())
        .collect();
    Some(Table {
        columns,
        rows,
        dropped,
        cut: None,
        hidden,
    })
}

fn column(key: &str, records: &[IndexMap<String, Json>]) -> Column {
    let cells: Vec<&Json> = records.iter().filter_map(|r| r.get(key)).collect();
    Column {
        key: key.to_string(),
        label: heading(key),
        kind: kind_of(key, &cells),
    }
}

/// A record's cell in `column`; a figure sent as text is read as a figure.
fn cell_of(record: &IndexMap<String, Json>, column: &Column) -> Json {
    match record.get(&column.key) {
        Some(Json::Str(text)) if column.kind == Kind::Number && FIGURE_TEXT.is_match(text) => text
            .parse()
            .map_or_else(|_| Json::str(text.clone()), Json::Num),
        Some(cell) => cell.clone(),
        None => Json::Null,
    }
}

/// The exchanges and currencies a read names in column `key`.
fn named_in<'a>(table: &'a Table, key: &str) -> Vec<&'a str> {
    let texts = table.index(key).into_iter().flat_map(|at| table.cells(at));
    texts
        .filter_map(|cell| match cell {
            Json::Str(text) if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn text_at<'a>(answer: &'a Json, key: &str) -> Option<&'a str> {
    match answer.get(key) {
        Some(Json::Str(text)) => Some(text),
        _ => None,
    }
}

/// The currency a read's money is in: the one it states, else rupees for a
/// broker's read. None when it states none or several, or holds a crypto
/// contract.
pub fn currency_of(
    table: &Table,
    answer: &Json,
    tool: &str,
    arguments: &Map<String, Value>,
) -> Option<String> {
    let mut exchanges = named_in(table, "exchange");
    exchanges.extend(text_at(answer, "exchange"));
    exchanges.extend(arguments.get("exchange").and_then(Value::as_str));
    if exchanges
        .iter()
        .any(|e| e.trim().eq_ignore_ascii_case(NOT_RUPEES))
    {
        return None;
    }
    let mut stated: BTreeSet<&str> = named_in(table, "currency").into_iter().collect();
    stated.extend(text_at(answer, "currency"));
    let mut stated = stated.into_iter().map(str::trim);
    match (stated.next(), stated.next()) {
        (None, _) => BROKER_READS.contains(&tool).then(|| RUPEES.to_string()),
        (Some(code), None) => (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()))
            .then(|| code.to_ascii_uppercase()),
        _ => None,
    }
}

/// The one exchange a read is on: the one it was asked for, else the one
/// all its rows name.
pub fn exchange_of(table: &Table, arguments: &Map<String, Value>) -> Option<String> {
    let asked = arguments.get("exchange").and_then(Value::as_str);
    if let Some(asked) = asked.map(str::trim).filter(|e| !e.is_empty()) {
        return Some(asked.to_uppercase());
    }
    let named: BTreeSet<String> = named_in(table, "exchange")
        .into_iter()
        .map(|e| e.trim().to_uppercase())
        .collect();
    (named.len() == 1)
        .then(|| named.into_iter().next())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table(payload: Value) -> Table {
        read_table(&Json::from_value(&payload), &[]).expect("a table")
    }

    fn keys(table: &Table) -> Vec<&str> {
        table.columns.iter().map(|c| c.key.as_str()).collect()
    }

    #[test]
    fn both_sides_of_an_option_chain_keep_their_price() {
        let chain = table(json!({"status": "success", "chain": [
            {"strike": 24000, "ce": {"ltp": 120.5}, "pe": {"ltp": 80.25}},
            {"strike": 24100, "ce": {"ltp": 70.0}, "pe": {"ltp": 130.0}},
        ]}));
        assert_eq!(keys(&chain), ["ce_ltp", "pe_ltp", "strike"]);
        assert_eq!(chain.figures(1), [Some(80.25), Some(130.0)]);
        // A record nested once keeps its own names.
        let quotes = table(json!({"results": [{"symbol": "INFY", "data": {"ltp": 1520.5}}]}));
        assert_eq!(keys(&quotes), ["ltp", "symbol"]);
    }

    /// A figure sent as text is a figure; an order number is not, and a
    /// missing figure stays missing.
    #[test]
    fn a_column_is_a_figure_a_time_or_text() {
        let book = table(json!([
            {"orderid": "240", "price": "342.50", "timestamp": "17-Dec-2026 10:54:03", "oi": null},
            {"orderid": "241", "price": 10, "timestamp": "17-Dec-2026 10:55:00", "oi": 5},
        ]));
        let kinds: Vec<(&str, Kind)> = book
            .columns
            .iter()
            .map(|c| (c.key.as_str(), c.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("oi", Kind::Number),
                ("orderid", Kind::Text),
                ("price", Kind::Number),
                ("timestamp", Kind::Time)
            ]
        );
        assert_eq!(book.figures(2), [Some(342.5), Some(10.0)]);
        assert_eq!(book.figures(0), [None, Some(5.0)]);
    }

    #[test]
    fn an_answer_without_rows_is_one_row_and_prose_is_no_table() {
        let funds = table(json!({"status": "success", "data": {"availablecash": "1000.00"}}));
        assert_eq!(funds.rows.len(), 1);
        assert_eq!(keys(&funds), ["availablecash", "status"]);
        assert_eq!(table(json!(22.4)).figures(0), [Some(22.4)]);
        for prose in [json!("Margins should hold."), json!(null), json!([1, 2])] {
            assert!(read_table(&Json::from_value(&prose), &[]).is_none());
        }
        let paged = table(json!({"columns": ["pe", "x"], "rows": [[22.4, "a"], [18.0, "b"]]}));
        assert_eq!(keys(&paged), ["pe", "x"]);
    }

    #[test]
    fn rows_and_columns_past_the_caps_are_told_not_hidden() {
        let many: Vec<Value> = (0..MAX_ROWS + 7).map(|i| json!({"ltp": i})).collect();
        let long = table(Value::Array(many));
        assert_eq!((long.rows.len(), long.dropped), (MAX_ROWS, 7));
        assert_eq!(
            long.left_out().as_deref(),
            Some("it holds 507 rows and the view reads its first 500")
        );
        let wide: Map<String, Value> = (0..MAX_COLUMNS + 2)
            .map(|i| (format!("c{i:02}"), json!(i)))
            .collect();
        let wide = Json::from_value(&json!([wide]));
        let read = read_table(&wide, &["c49".into()]).expect("a table");
        assert_eq!(read.columns.len(), MAX_COLUMNS + 1);
        assert_eq!(read.hidden[0].key, "c48");
    }

    #[test]
    fn money_is_in_rupees_only_where_that_is_known() {
        let none = Map::new();
        let rows = json!([{"symbol": "INFY", "pnl": 5.0}]);
        let currency = |payload: &Value, tool: &str, asked: &Map<String, Value>| {
            let answer = Json::from_value(payload);
            currency_of(&table(payload.clone()), &answer, tool, asked)
        };
        assert_eq!(
            currency(&rows, "get_positions", &none).as_deref(),
            Some("INR")
        );
        assert_eq!(currency(&rows, "call_mcp_tool", &none), None);
        let crypto = json!([{"exchange": "crypto", "pnl": 5.0}]);
        assert_eq!(currency(&crypto, "get_positions", &none), None);
        let asked = json!({"exchange": "CRYPTO"}).as_object().cloned();
        assert_eq!(
            currency(&rows, "get_history", &asked.unwrap_or_default()),
            None
        );
        let stated = json!([{"currency": "usd", "pnl": 1}, {"currency": "usd", "pnl": 2}]);
        assert_eq!(
            currency(&stated, "get_positions", &none).as_deref(),
            Some("USD")
        );
        let mixed = json!([{"currency": "USD", "pnl": 1}, {"currency": "INR", "pnl": 2}]);
        assert_eq!(currency(&mixed, "get_positions", &none), None);
    }
}
