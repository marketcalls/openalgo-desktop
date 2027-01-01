//! `show_data`: draw a result this turn already read, as the view its shape
//! calls for (the web's `services/agent/tools/show_data.py`).
//!
//! The model names a kept result (`r1-kqd`, the `result` attribute of a
//! read's `<tool_result>` block) and the shape it wants. The view is chosen
//! in code ([`crate::agent::data`]) from the stored answer, so no figure
//! passes through the model's arguments. A result that does not fit the
//! shape is drawn as a table, with a line saying why.
//!
//! It reads only what the turn holds in memory and the market calendar.

use super::specs;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::contract::viz::DATA_VIEW_KIND;
use crate::agent::data::results::{Kept, TurnResults, CONNECTOR_READ};
use crate::agent::data::shapes::{choose, Drawn, Market, Options, Shape, MAX_SOURCES};
use crate::agent::data::table::{currency_of, exchange_of, read_table, Named, Table};
use crate::agent::indicators::json::Json;
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::redact::{is_secret_key, redact};
use crate::agent::tools::values::quote;
use crate::services::market_calendar_service::session_window;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const SHOW_TOOL: &str = "show_data";
/// The shape a model asks for when the code is to say which one fits.
const AUTO: &str = "auto";
const MAX_TITLE_CHARS: usize = 100;
const MAX_KEY_CHARS: usize = 80;
const MAX_VALUES: usize = 8;
const MAX_LIMIT: u64 = 25;
/// Results a refusal lists for the model to choose from.
const LISTED: usize = 12;
/// Where figures that are not a stored result are drawn instead. The web
/// sends them through `read_ui_guide` and cites with `WebSources`, which the
/// desktop's `render_ui` does not have.
const TO_RENDER_UI: &str = "Figures from a web page, the operator or your own working are drawn with render_ui, citing the page in your answer. Never type a price, a candle or anything worked out from them (change, % change, 52-week high or low, VWAP), traded volume, open interest, a Greek, or an account figure (your P&L, funds, holdings, positions): read it with a tool.";

pub const GROUP: ToolGroup = ToolGroup {
    key: "show_data",
    surfaces: Surfaces::ALL,
    requires: &[],
    order: 45,
    description: "Draw a result this turn read as the chart or card its shape calls for: a ranking, a change, parts of a whole, lines over time and the rest. The view and its figures come from the stored result; the model names it and types no figure.",
    build,
};

fn build(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, SHOW_TOOL)
        .map(|spec| Arc::new(ShowData(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// `show_data(shape, source, options, title)`.
struct ShowData(ToolSpec);

#[async_trait]
impl AgentTool for ShowData {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let asked = match Asked::read(&args, &ctx.results) {
            Ok(asked) => asked,
            Err(refusal) => return refusal,
        };
        let now = ctx.app.now();
        // The market calendar is a database read.
        let drawn = ctx
            .app
            .off_runtime(move |app| asked.draw(app, now).map(|drawn| (asked, drawn)))
            .await;
        match drawn {
            Ok(Ok((asked, drawn))) => show(ctx, &asked, drawn),
            Ok(Err(refusal)) => refusal,
            Err(e) => {
                tracing::error!("Agent view could not be worked out: {}", e);
                ToolOutcome::Retry(
                    "The view could not be worked out inside OpenAlgo. Answer from the results already read, without a view.".into(),
                )
            }
        }
    }
}

/// What the model asked to see.
struct Asked {
    /// The shape's own word, `auto` included.
    word: String,
    shape: Option<Shape>,
    kept: Vec<Kept>,
    options: Options,
    title: String,
}

impl Asked {
    fn read(args: &Map<String, Value>, results: &TurnResults) -> Result<Asked, ToolOutcome> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
        let word = text("shape").to_string();
        let shape = Shape::named(&word);
        if shape.is_none() && word != AUTO {
            let names: Vec<&str> = Shape::ALL.into_iter().map(Shape::name).collect();
            return Err(ToolOutcome::invalid_argument(
                "shape",
                &format!("{} is not a shape.", quote(&cut(&word, 40))),
                Some(&format!("Use one of: {}, {AUTO}.", names.join(", "))),
            ));
        }
        let title: Vec<&str> = text("title").split_whitespace().collect();
        Ok(Asked {
            shape,
            kept: kept(args.get("source"), results)?,
            options: options(args.get("options"))?,
            title: cut(&title.join(" "), MAX_TITLE_CHARS),
            word,
        })
    }

    /// The results by label, tool and name, as the model reads them.
    fn named(&self) -> String {
        self.kept.iter().map(named).collect::<Vec<_>>().join(", ")
    }

    fn draw(&self, app: &AppState, now: DateTime<Utc>) -> Result<Drawn, ToolOutcome> {
        let mut columns = self.options.values.clone();
        columns.extend(self.options.value.clone());
        let sources = self
            .kept
            .iter()
            .map(|one| source(one, &columns))
            .collect::<Result<Vec<Named>, ToolOutcome>>()?;
        let session = |day: NaiveDate, exchange: &str| {
            let window = session_window(app, day, exchange)?;
            DateTime::from_timestamp_millis(window.start_ms)
                .zip(DateTime::from_timestamp_millis(window.end_ms))
        };
        let market = Market {
            now,
            session: &session,
        };
        Ok(choose(self.shape, &sources, &self.options, &market))
    }
}

fn cut(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn named(kept: &Kept) -> String {
    format!("{} ({} {})", kept.label, kept.tool, kept.name())
}

/// The model's answer, its keys in the web's order.
#[derive(Serialize)]
struct Answer<'a> {
    drawn: &'a str,
    shape: &'a str,
    from: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    table_because: Option<&'a str>,
    next: &'a str,
}

/// Put the view on screen, and what the model is told of it: never its
/// figures.
fn show(ctx: &ToolCtx, asked: &Asked, drawn: Drawn) -> ToolOutcome {
    let from = asked.named();
    let sources: Vec<Value> = asked
        .kept
        .iter()
        .map(|one| json!({"label": one.label, "tool": one.tool, "name": one.name()}))
        .collect();
    let mut spec = Map::new();
    for (key, value) in [
        ("view", json!(drawn.view)),
        ("shape", json!(drawn.shape.name())),
        ("asked", json!(asked.word)),
        ("reason", json!(drawn.reason)),
        ("chart", drawn.chart),
        ("table", drawn.table),
        ("sources", Value::Array(sources)),
    ] {
        spec.insert(key.into(), value);
    }
    let source = format!("Data: {from}");
    let shown = ctx
        .viz
        .emit(SHOW_TOOL, DATA_VIEW_KIND, spec, &asked.title, &source);
    if !shown {
        let why = ctx.viz.view_not_drawn(&from);
        return ToolOutcome::Ok(wrap_tool_result(SHOW_TOOL, &why, &[]));
    }
    let answer = ToolOutcome::json_ordered(&Answer {
        drawn: drawn.view,
        shape: drawn.shape.name(),
        from: &from,
        table_because: drawn.reason.as_deref(),
        next: "Say what it shows in a line or two; the view carries the figures.",
    });
    ToolOutcome::Ok(wrap_tool_result(SHOW_TOOL, answer.text(), &[]))
}

/// The results `source` names: one label, a list, or a list some models
/// send as JSON text. Each is drawn once.
fn kept(source: Option<&Value>, results: &TurnResults) -> Result<Vec<Kept>, ToolOutcome> {
    let listed = match source {
        Some(Value::String(text)) if text.trim_start().starts_with('[') => {
            serde_json::from_str(text).unwrap_or_else(|_| json!([text]))
        }
        Some(Value::Array(labels)) => json!(labels),
        Some(one) => json!([one]),
        None => Value::Null,
    };
    let labels = listed.as_array().map(Vec::as_slice).unwrap_or_default();
    if !(1..=MAX_SOURCES).contains(&labels.len()) {
        return Err(ToolOutcome::invalid_argument(
            "source",
            "it takes one result label or a list of 1 to 5.",
            None,
        ));
    }
    let mut found: Vec<Kept> = Vec::new();
    for label in labels {
        let text = label.as_str().unwrap_or_default();
        let Some(kept) = results.get(text) else {
            return Err(ToolOutcome::invalid_argument(
                "source",
                &not_kept(text, results),
                Some(&known(results)),
            ));
        };
        if found.iter().all(|one| one.label != kept.label) {
            found.push(kept);
        }
    }
    Ok(found)
}

fn not_kept(label: &str, results: &TurnResults) -> String {
    if results.from_elsewhere(label) {
        return format!(
            "{label} is a result of an earlier turn or another chat, and only what this turn read is drawn."
        );
    }
    format!(
        "{} is not a result a tool read in this turn. {TO_RENDER_UI}",
        quote(&cut(label, 24))
    )
}

fn known(results: &TurnResults) -> String {
    let all = results.all();
    if all.is_empty() {
        return "Nothing was read this turn yet: read the figures with a data tool first, then pass the result label its answer carries.".into();
    }
    let latest: Vec<String> = all
        .iter()
        .skip(all.len().saturating_sub(LISTED))
        .map(named)
        .collect();
    format!("This turn's results: {}.", latest.join(", "))
}

/// A kept read as a named table, with the currency its money is in, its
/// exchange, and what the read left out. `columns` are read however wide
/// the result is.
fn source(kept: &Kept, columns: &[String]) -> Result<Named, ToolOutcome> {
    let answer = answer(kept);
    let Some(mut table) = read_table(answer, columns) else {
        return Err(ToolOutcome::invalid_argument(
            "source",
            &format!("{} ({}) holds no rows to draw.", kept.label, kept.tool),
            Some(&format!(
                "Draw a result whose answer lists rows. {TO_RENDER_UI}"
            )),
        ));
    };
    table.cut = kept.cut.clone();
    hide_secrets(&mut table);
    Ok(Named {
        name: kept.name(),
        currency: currency_of(&table, answer, &kept.tool, &kept.arguments),
        exchange: exchange_of(&table, &kept.arguments),
        table,
    })
}

/// A view is on screen and in the stored answer, so a secret a read holds
/// is hidden in it as it is in the list of tool calls.
fn hide_secrets(table: &mut Table) {
    let Table { columns, rows, .. } = table;
    for (at, column) in columns.iter().enumerate() {
        let secret = is_secret_key(&column.key);
        for cell in rows.iter_mut().filter_map(|row| row.get_mut(at)) {
            if secret || matches!(cell, Json::Str(_)) {
                let shown = redact(&json!({ column.key.as_str(): &*cell }));
                *cell = Json::from_value(&shown[column.key.as_str()]);
            }
        }
    }
}

/// What the read answered: a connector's page without the server around it.
fn answer(kept: &Kept) -> &Json {
    let content = (kept.tool == CONNECTOR_READ)
        .then(|| kept.payload.get("content"))
        .flatten();
    content.unwrap_or(&kept.payload)
}

/// The options a shape reads: column names, a row limit and a sort. Never
/// a figure.
fn options(asked: Option<&Value>) -> Result<Options, ToolOutcome> {
    let refuse = |field: &str, reason: &str, fix: Option<&str>| {
        Err(ToolOutcome::invalid_argument(field, reason, fix))
    };
    let given = match asked {
        None | Some(Value::Null) => return Ok(Options::default()),
        Some(Value::Object(given)) => given,
        Some(_) => {
            let example = Some("Example: {\"value\": \"ltp\"}.");
            return refuse("options", "it must be an object.", example);
        }
    };
    let mut read = Options::default();
    for (key, value) in given.iter().filter(|(_, value)| !value.is_null()) {
        match (key.as_str(), value) {
            ("value", Value::String(name)) if !name.trim().is_empty() => {
                read.value = Some(cut(name.trim(), MAX_KEY_CHARS));
            }
            ("value", _) => {
                let why = "it must name one column of the result.";
                return refuse("options.value", why, None);
            }
            ("values", Value::Array(names)) if names.iter().all(Value::is_string) => {
                read.values = names
                    .iter()
                    .filter_map(Value::as_str)
                    .take(MAX_VALUES)
                    .map(|name| cut(name.trim(), MAX_KEY_CHARS))
                    .collect();
            }
            ("values", _) => {
                return refuse("options.values", "it must be a list of column names.", None);
            }
            ("limit", value) => match value.as_u64().filter(|n| (1..=MAX_LIMIT).contains(n)) {
                Some(limit) => read.limit = usize::try_from(limit).ok(),
                None => {
                    let why = "it must be a whole number from 1 to 25.";
                    return refuse("options.limit", why, None);
                }
            },
            ("sort", value) => match value.as_str() {
                Some("asc") => read.ascending = true,
                Some("desc") => read.ascending = false,
                _ => return refuse("options.sort", "it must be desc or asc.", None),
            },
            (unknown, _) => {
                return refuse(
                    "options",
                    &format!("{} is not an option.", cut(unknown, 20)),
                    Some("Options name columns, never figures: value, values, limit, sort."),
                );
            }
        }
    }
    Ok(read)
}

#[cfg(test)]
mod tests;
