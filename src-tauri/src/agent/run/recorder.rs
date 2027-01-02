//! One turn's frames folded into the stored answer (the web's
//! `_TurnRecorder`).
//!
//! The prose is the token deltas, with a paragraph between what was written
//! before a tool call and after it; each tool call is one timeline entry that
//! knows how much of the prose came before it (`at`) and carries the media it
//! showed (`media`, up to [`MAX_STORED_MEDIA`] in an answer) and the page of its
//! connector's it came with (`app`, up to [`MAX_TURN_APPS`]); everything else beside
//! the prose (notices, errors, a confirmation, the questions asked, up to four
//! charts, four `show_data` views, eight data tool cards and eight views of
//! `render_ui`, the last usage) goes in `notices`, in the order it happened,
//! with the run id last so an edit can forget the run.

use crate::agent::contract::frames::{Frame, ShownPage, Usage};
use crate::agent::contract::viz::{Counted, MAX_TURN_APPS, MAX_TURN_CHARTS, MAX_TURN_VIEWS};
use serde_json::{json, Map, Value};

/// How many data tool cards one stored turn keeps (the web's
/// `MAX_STORED_SNAPSHOTS`), beside its [`MAX_TURN_CHARTS`] charts.
pub const MAX_STORED_SNAPSHOTS: usize = 8;

/// How many views of `render_ui` one stored turn keeps (the web's).
pub const MAX_STORED_VIEWS: usize = 8;

/// How many images, videos and sounds of connectors one stored turn keeps,
/// over all its calls (the web's).
pub const MAX_STORED_MEDIA: usize = 24;
/// The card of a connector that wants a sign-in (the web's
/// `CONNECTOR_CARD`).
pub(crate) const SIGN_IN_CARD: &str = "connector_sign_in";

/// What to add before the first prose after a tool call (the web's
/// `prose_after_step`): a paragraph break where neither side has a space, so
/// an answer never reads "guesses.I've drawn". The page joins it the same way.
pub(crate) fn break_after_step(before: &str, delta: &str) -> &'static str {
    let apart = before.is_empty()
        || before.ends_with(char::is_whitespace)
        || delta.starts_with(char::is_whitespace);
    if apart {
        ""
    } else {
        "\n\n"
    }
}

#[derive(Debug, Default)]
pub struct TurnRecorder {
    text: String,
    /// A tool ran since the last prose.
    step_since_text: bool,
    tools: Vec<Map<String, Value>>,
    /// What the trader was told before the run began; no answer by itself.
    opening: Vec<Value>,
    notices: Vec<Value>,
    viz: Vec<Value>,
    charts: usize,
    views: usize,
    snapshots: usize,
    drawn: usize,
    media: usize,
    apps: usize,
    usage: Option<Usage>,
    pub run_id: String,
    pub session_id: String,
    pub paused: bool,
}

impl TurnRecorder {
    pub fn observe(&mut self, frame: &Frame) {
        match frame {
            Frame::Token { delta } if delta.is_empty() => {}
            Frame::Token { delta } => {
                if std::mem::take(&mut self.step_since_text) {
                    let between = break_after_step(&self.text, delta);
                    self.text.push_str(between);
                }
                self.text.push_str(delta);
            }
            Frame::Ui { delta, view, pages } => {
                if self.drawn < MAX_STORED_VIEWS {
                    self.drawn += 1;
                    self.viz.push(stored_view(delta, view, pages));
                }
            }
            Frame::Start {
                run_id, session_id, ..
            } => {
                self.run_id = run_id.clone();
                self.session_id = session_id.clone();
            }
            Frame::ToolStart {
                id,
                name,
                args,
                writes,
            } => {
                let mut e = Map::new();
                e.insert("id".into(), json!(id));
                e.insert("name".into(), json!(name));
                e.insert("args".into(), Value::Object(args.clone()));
                // As a browser counts it: the page cuts the answer there.
                e.insert("at".into(), json!(self.text.encode_utf16().count()));
                if *writes {
                    e.insert("writes".into(), json!(true));
                }
                self.tools.push(e);
                self.step_since_text = true;
            }
            Frame::ToolEnd {
                id,
                name,
                ok,
                result,
                duration,
                loaded,
                failed,
                reason,
                unclear,
            } => {
                let open = self
                    .tools
                    .iter()
                    .rposition(|e| e.get("id") == Some(&json!(id)) && !e.contains_key("ok"));
                let index = match open {
                    Some(i) => i,
                    None => {
                        let mut e = Map::new();
                        e.insert("id".into(), json!(id));
                        e.insert("name".into(), json!(name));
                        self.tools.push(e);
                        self.tools.len() - 1
                    }
                };
                let entry = &mut self.tools[index];
                entry.insert("ok".into(), json!(ok));
                entry.insert("result".into(), result.clone());
                entry.insert("duration".into(), json!(duration));
                for (field, holds) in [("loaded", loaded), ("failed", failed), ("unclear", unclear)]
                {
                    if *holds {
                        entry.insert(field.into(), json!(true));
                    }
                }
                if let Some(reason) = reason {
                    entry.insert("reason".into(), json!(reason));
                }
            }
            Frame::Viz { kind, .. } => self.keep_card(Counted::of(kind), frame),
            Frame::Media { tool_id, items } => self.keep_media(tool_id, items),
            Frame::McpApp { tool_id, shown } => self.keep_app(tool_id, shown),
            Frame::Usage(usage) => self.usage = Some(usage.clone()),
            Frame::Notice { .. }
            | Frame::Error { .. }
            | Frame::Question { .. }
            | Frame::QuickModel { .. } => self.tell(frame.to_value()),
            Frame::Confirm { .. } => {
                self.paused = true;
                self.notices.push(frame.to_value());
            }
            Frame::Reasoning { .. }
            | Frame::ChartCommand { .. }
            | Frame::Compaction { .. }
            | Frame::Steered { .. }
            | Frame::Status { .. }
            | Frame::Done { .. } => {}
        }
    }

    /// The entry of a call; none for one the turn did not make.
    fn call(&mut self, tool_id: &str) -> Option<&mut Map<String, Value>> {
        let id = json!(tool_id);
        self.tools.iter_mut().rfind(|e| e.get("id") == Some(&id))
    }

    /// Put the page a call came with on its entry: one, and the first.
    fn keep_app(&mut self, tool_id: &str, shown: &ShownPage) {
        let is_full = self.apps >= MAX_TURN_APPS;
        let entry = self.call(tool_id).filter(|e| !e.contains_key("app"));
        if let Some(entry) = entry.filter(|_| !is_full) {
            entry.insert("app".into(), json!(shown));
            self.apps += 1;
        }
    }

    /// Put what a call showed on its entry; for a call the turn did not make,
    /// nothing.
    fn keep_media(&mut self, tool_id: &str, items: &[Value]) {
        let room = MAX_STORED_MEDIA - self.media;
        let Some(entry) = self.call(tool_id) else {
            return;
        };
        let new: Vec<Value> = items.iter().take(room).cloned().collect();
        let added = new.len();
        if new.is_empty() {
            return;
        }
        match entry.get_mut("media").and_then(Value::as_array_mut) {
            Some(kept) => kept.extend(new),
            None => {
                entry.insert("media".into(), Value::Array(new));
            }
        }
        self.media += added;
    }

    /// Keep a chart, a view or a card, up to what one answer may hold.
    fn keep_card(&mut self, counted: Counted, frame: &Frame) {
        let (kept, most) = match counted {
            Counted::Chart => (&mut self.charts, MAX_TURN_CHARTS),
            Counted::View => (&mut self.views, MAX_TURN_VIEWS),
            Counted::Card => (&mut self.snapshots, MAX_STORED_SNAPSHOTS),
        };
        if *kept < most {
            *kept += 1;
            self.viz.push(frame.to_value());
        }
    }

    /// Keep what the trader was told beside the prose.
    fn tell(&mut self, told: Value) {
        if self.run_id.is_empty() {
            self.opening.push(told);
        } else {
            self.notices.push(told);
        }
    }

    /// What was written up to here, as an answer of its own; what follows is
    /// another answer of the same run. The usage counts for the whole run,
    /// so it stays with the last one; what was told before the run stays with
    /// the first that has something in it.
    pub fn split(&mut self) -> TurnRecorder {
        let opening = if self.has_content() {
            Vec::new()
        } else {
            std::mem::take(&mut self.opening)
        };
        let next = TurnRecorder {
            opening,
            run_id: self.run_id.clone(),
            session_id: self.session_id.clone(),
            usage: self.usage.take(),
            ..TurnRecorder::default()
        };
        std::mem::replace(self, next)
    }

    /// Undo a [`TurnRecorder::split`] nothing was written after.
    pub fn rejoin(&mut self, mut before: TurnRecorder) {
        before.usage = self.usage.take();
        before.opening.append(&mut self.opening);
        *self = before;
    }

    pub fn content(&self) -> &str {
        &self.text
    }

    /// The cards, charts and views it drew, as the chat keeps them.
    pub fn drawn(&self) -> &[Value] {
        &self.viz
    }

    /// The cards on which the bot asked the trader something.
    pub fn questions(&self) -> Vec<Value> {
        let asked = self.notices.iter().filter(|n| n["type"] == "question");
        asked.cloned().collect()
    }

    /// The page of the first connector that wanted a sign-in (the web's
    /// `connector_page`).
    pub fn sign_in_page(&self) -> Option<String> {
        let mut cards = self.viz.iter().filter(|v| v["kind"] == SIGN_IN_CARD);
        cards.find_map(|v| Some(v["spec"]["page"].as_str()?.to_string()))
    }

    /// What the trader was told last of something that went wrong.
    pub fn failure(&self) -> Option<&str> {
        let mut told = self.notices.iter().rev();
        told.find(|n| n["type"] == "error")?["message"].as_str()
    }

    pub fn tools(&self) -> Option<Value> {
        (!self.tools.is_empty())
            .then(|| Value::Array(self.tools.iter().cloned().map(Value::Object).collect()))
    }

    /// What the turn used, from its last usage frame.
    pub fn usage(&self) -> Option<&Usage> {
        self.usage.as_ref()
    }

    /// Everything beside the prose, in the order it happened.
    pub fn sidecar(&self) -> Option<Value> {
        let mut entries = self.opening.clone();
        entries.extend(self.notices.iter().cloned());
        entries.extend(self.viz.iter().cloned());
        if let Some(u) = &self.usage {
            entries.push(Frame::Usage(u.clone()).to_value());
        }
        if !self.run_id.is_empty() {
            entries.push(json!({"type": "run", "run_id": self.run_id}));
        }
        (!entries.is_empty()).then_some(Value::Array(entries))
    }

    /// Whether the turn produced anything worth storing.
    pub fn has_content(&self) -> bool {
        !self.text.is_empty()
            || !self.tools.is_empty()
            || !self.notices.is_empty()
            || !self.viz.is_empty()
            || self.usage.is_some()
    }
}

/// One view as the answer keeps it. `views::state` adds what the trader
/// picks in it under `state`.
fn stored_view(markup: &str, view: &str, pages: &[String]) -> Value {
    let mut entry = json!({"type": "ui", "content": markup});
    if !view.is_empty() {
        entry["view"] = json!(view);
    }
    if !pages.is_empty() {
        entry["pages"] = json!(pages);
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::frames::{DoneReason, NoticeLevel, Usage, WireId};

    /// The cards of the data tools and the `show_data` views each have their
    /// own share, so neither pushes a chart out of the stored answer.
    #[test]
    fn cards_views_and_charts_are_kept_apart() {
        let drawn = |kind: &str| Frame::Viz {
            kind: kind.into(),
            spec: Map::new(),
            title: String::new(),
            source: String::new(),
        };
        let mut r = TurnRecorder::default();
        for _ in 0..MAX_STORED_SNAPSHOTS + 2 {
            r.observe(&drawn("snapshot"));
        }
        for _ in 0..MAX_TURN_VIEWS + 2 {
            r.observe(&drawn("data_view"));
        }
        for _ in 0..MAX_TURN_CHARTS + 2 {
            r.observe(&drawn("candles"));
        }
        let kept = r.sidecar().unwrap_or_default();
        let of = |kind: &str| {
            let entries = kept.as_array().into_iter().flatten();
            entries.filter(|e| e["kind"] == kind).count()
        };
        assert_eq!((of("snapshot"), of("data_view"), of("candles")), (8, 4, 4));
    }

    #[test]
    fn a_turn_is_folded_as_the_web_folds_it() {
        let mut r = TurnRecorder::default();
        let frames = vec![
            Frame::Start {
                run_id: "r1".into(),
                session_id: "s1".into(),
                conversation_id: WireId::Number(1),
                user_message_id: WireId::Number(2),
            },
            Frame::Token {
                delta: "Hel".into(),
            },
            Frame::ToolStart {
                id: "c1".into(),
                name: "get_quote".into(),
                args: Map::new(),
                writes: false,
            },
            Frame::ToolEnd {
                id: "c1".into(),
                name: "get_quote".into(),
                ok: true,
                result: json!("{}"),
                duration: Some(0.5),
                loaded: false,
                failed: false,
                reason: None,
                unclear: false,
            },
            Frame::Notice {
                level: NoticeLevel::Info,
                message: "n".into(),
            },
            drawn("a", "0123456789ab", &["https://www.nseindia.com/a"]),
            drawn("b", "ba9876543210", &[]),
            Frame::Usage(Usage {
                input_tokens: 1,
                ..Default::default()
            }),
            Frame::Usage(Usage {
                input_tokens: 2,
                ..Default::default()
            }),
            Frame::Token { delta: "lo".into() },
            Frame::Done {
                reason: DoneReason::Stop,
            },
        ];
        for _ in 0..6 {
            r.observe(&Frame::Viz {
                kind: "candles".into(),
                spec: Map::new(),
                title: String::new(),
                source: String::new(),
            });
        }
        for f in &frames {
            r.observe(f);
        }
        assert_eq!(r.content(), "Hel\n\nlo");
        assert_eq!(
            r.tools().unwrap()[0],
            json!({"id": "c1", "name": "get_quote", "args": {}, "at": 3,
                "ok": true, "result": "{}", "duration": 0.5})
        );
        let side = r.sidecar().unwrap();
        let types: Vec<&str> = side
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            ["notice", "viz", "viz", "viz", "viz", "ui", "ui", "usage", "run"]
        );
        assert_eq!(
            side[5],
            json!({
                "type": "ui",
                "content": "a",
                "view": "0123456789ab",
                "pages": ["https://www.nseindia.com/a"],
            })
        );
        assert_eq!(
            side[6],
            json!({"type": "ui", "content": "b", "view": "ba9876543210"})
        );
        assert_eq!(side[7]["input_tokens"], 2);
        assert_eq!(side[8]["run_id"], "r1");
    }

    fn drawn(markup: &str, view: &str, pages: &[&str]) -> Frame {
        Frame::Ui {
            delta: markup.into(),
            view: view.into(),
            pages: pages.iter().map(|page| page.to_string()).collect(),
        }
    }

    fn call(id: &str) -> Frame {
        Frame::ToolStart {
            id: id.into(),
            name: "call_mcp_tool".into(),
            args: Map::new(),
            writes: false,
        }
    }

    fn media(id: &str, names: std::ops::Range<usize>) -> Frame {
        let items = names.map(|n| json!({"id": n, "state": "ready"})).collect();
        let tool_id = String::new();
        Frame::Media { tool_id, items }.of_call(id)
    }

    #[test]
    fn media_is_kept_on_its_call_up_to_what_an_answer_may_hold() {
        let mut r = TurnRecorder::default();
        for frame in [
            call("c1"),
            call("c2"),
            media("c1", 0..2),
            media("c2", 2..3),
            media("c1", 3..4),
            media("gone", 4..9),
            media("c2", 9..90),
            media("c1", 90..91),
        ] {
            r.observe(&frame);
        }
        let tools = r.tools().unwrap();
        let ids = |at: usize| -> Vec<u64> {
            let items = tools[at]["media"].as_array().unwrap().iter();
            items.map(|item| item["id"].as_u64().unwrap()).collect()
        };
        assert_eq!(ids(0), [0, 1, 3]);
        assert_eq!(ids(1), std::iter::once(2).chain(9..29).collect::<Vec<_>>());
        assert_eq!(ids(0).len() + ids(1).len(), MAX_STORED_MEDIA);
        assert_eq!(tools.as_array().unwrap().len(), 2);
    }

    fn page_of(id: &str, server: &str) -> Frame {
        let (tool_id, page) = (String::new(), "a".repeat(64));
        let shown = ShownPage {
            server: server.into(),
            server_title: "Draw".into(),
            tool: "create_view".into(),
            tool_title: "Draw Diagram".into(),
            page,
            call: "c".repeat(64),
        };
        Frame::McpApp { tool_id, shown }.of_call(id)
    }

    /// Web `test_the_stored_turn_keeps_the_view_on_its_call_for_the_reload`.
    #[test]
    fn a_page_is_kept_on_its_call_and_no_more_than_an_answer_shows() {
        let mut r = TurnRecorder::default();
        for at in 0..MAX_TURN_APPS + 2 {
            let id = format!("c{at}");
            r.observe(&call(&id));
            r.observe(&page_of(&id, "draw"));
        }
        // The first of a call stays, and one of no call is nobody's.
        r.observe(&page_of("c0", "other"));
        r.observe(&page_of("gone", "draw"));
        let tools = r.tools().unwrap();
        let tools = tools.as_array().unwrap();
        let kept: Vec<&Value> = tools.iter().filter_map(|t| t.get("app")).collect();
        assert_eq!(kept.len(), MAX_TURN_APPS);
        let first = json!({"server": "draw", "server_title": "Draw", "tool": "create_view",
            "tool_title": "Draw Diagram", "page": "a".repeat(64), "call": "c".repeat(64)});
        assert_eq!(kept[0], &first);
        assert_eq!(tools.len(), MAX_TURN_APPS + 2);
    }

    /// Web `test_a_media_frame_is_addressed_to_its_call`.
    #[test]
    fn a_frame_is_addressed_to_its_call_once() {
        let named = Frame::Media {
            tool_id: "c1".into(),
            items: vec![],
        };
        assert_eq!(named.clone().of_call("c2"), named);
        assert_eq!(drawn("a", "", &[]).of_call("c2"), drawn("a", "", &[]));
    }

    /// An answer that draws without end does not grow the stored chat.
    #[test]
    fn the_first_eight_views_of_an_answer_are_kept() {
        let mut r = TurnRecorder::default();
        for at in 0..MAX_STORED_VIEWS + 3 {
            r.observe(&drawn(&format!("v{at}"), "0123456789ab", &[]));
        }
        let kept = r.sidecar().unwrap();
        let contents: Vec<&str> = kept
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["content"].as_str())
            .collect();
        assert_eq!(contents, ["v0", "v1", "v2", "v3", "v4", "v5", "v6", "v7"]);
    }

    /// The web's `test_a_stored_tool_call_keeps_where_the_answer_was_when_it_
    /// started` and `test_the_turn_keeps_it_for_a_reload`.
    #[test]
    fn a_step_keeps_its_place_and_what_became_of_it() {
        let text = |delta: &str| Frame::Token {
            delta: delta.into(),
        };
        let start = |id: &str, writes| Frame::ToolStart {
            id: id.into(),
            name: "place_order".into(),
            args: Map::new(),
            writes,
        };
        let end = |id: &str, failed, reason: Option<&str>, unclear| Frame::ToolEnd {
            id: id.into(),
            name: "place_order".into(),
            ok: true,
            result: json!("r"),
            duration: None,
            loaded: id == "c4",
            failed,
            reason: reason.map(String::from),
            unclear,
        };
        let mut r = TurnRecorder::default();
        for frame in [
            text("Checking \u{1f4c8} funds. "),
            start("c1", false),
            end("c1", false, None, false),
            text("You have enough."),
            start("c2", true),
            end("c2", true, Some("RMS: blocked"), false),
            start("c3", true),
            end("c3", false, None, true),
            start("c4", false),
            end("c4", false, None, false),
            text("Nothing"),
            text(" was sent."),
        ] {
            r.observe(&frame);
        }
        assert_eq!(
            r.content(),
            "Checking \u{1f4c8} funds. You have enough.\n\nNothing was sent."
        );
        let tools = r.tools().unwrap();
        let place = |n: usize| tools[n]["at"].as_i64().unwrap();
        assert_eq!((place(0), place(1), place(2)), (19, 35, 35));
        let said = |n: usize| {
            ["writes", "failed", "reason", "unclear"].map(|field| tools[n].get(field).cloned())
        };
        assert_eq!(said(0), [None, None, None, None]);
        let yes = Some(json!(true));
        assert_eq!(
            said(1),
            [yes.clone(), yes.clone(), Some(json!("RMS: blocked")), None]
        );
        assert_eq!(said(2), [yes.clone(), None, None, yes.clone()]);
        assert_eq!(said(3), [None, None, None, None]);
        let loaded: Vec<_> = (0..4).map(|n| tools[n].get("loaded").cloned()).collect();
        assert_eq!(loaded, [None, None, None, yes]);
    }

    /// The web's `_TurnRecorder.steered`: the run's usage stands once, under
    /// its last answer, and each answer names the run an edit forgets.
    #[test]
    fn a_message_taken_in_ends_one_answer_and_begins_the_next() {
        let kinds = |r: &TurnRecorder| -> Vec<String> {
            let side = r.sidecar().unwrap_or_default();
            side.as_array()
                .into_iter()
                .flatten()
                .map(|e| e["type"].as_str().unwrap().to_string())
                .collect()
        };
        let text = |delta: &str| Frame::Token {
            delta: delta.into(),
        };
        let mut r = TurnRecorder::default();
        r.observe(&Frame::Start {
            run_id: "r1".into(),
            session_id: "s1".into(),
            conversation_id: WireId::Number(1),
            user_message_id: WireId::Number(2),
        });
        r.observe(&text("One."));
        r.observe(&Frame::Usage(Usage::default()));
        let before = r.split();
        assert_eq!(before.content(), "One.");
        assert_eq!(kinds(&before), ["run"]);
        assert!(!r.split().has_content(), "a second message right after it");
        r.observe(&text("Two."));
        assert_eq!(r.content(), "Two.");
        assert_eq!(kinds(&r), ["usage", "run"]);

        // Not stored: the answer goes on as if it was never taken apart.
        let before = r.split();
        r.rejoin(before);
        assert_eq!(r.content(), "Two.");
        assert_eq!(kinds(&r), ["usage", "run"]);
    }

    /// The web's `restart`: each stored answer of a run keeps its own eight.
    #[test]
    fn the_answer_after_a_message_taken_in_keeps_eight_views_of_its_own() {
        let drawn = |view: usize| Frame::Ui {
            delta: "root = Col([])".into(),
            view: format!("{view:012}"),
            pages: Vec::new(),
        };
        let kept = |r: &TurnRecorder| {
            let side = r.sidecar().unwrap_or_default();
            side.as_array().map_or(0, Vec::len)
        };
        let mut r = TurnRecorder::default();
        (0..MAX_STORED_VIEWS + 1).for_each(|n| r.observe(&drawn(n)));
        let before = r.split();
        assert_eq!((kept(&before), kept(&r)), (MAX_STORED_VIEWS, 0));
        (0..MAX_STORED_VIEWS + 1).for_each(|n| r.observe(&drawn(n)));
        assert_eq!(kept(&r), MAX_STORED_VIEWS);
    }

    /// A question whose answer was stopped at once leaves no empty answer
    /// behind, only because a warning or the quick model was told of first.
    #[test]
    fn what_is_told_before_the_run_is_stored_with_its_answer_and_is_none_itself() {
        let kinds = |r: &TurnRecorder| -> Vec<String> {
            let side = r.sidecar().unwrap_or_default();
            side.as_array()
                .into_iter()
                .flatten()
                .map(|e| e["type"].as_str().unwrap().to_string())
                .collect()
        };
        let warning = Frame::Notice {
            level: NoticeLevel::Warning,
            message: "n".into(),
        };
        let mut r = TurnRecorder::default();
        r.observe(&Frame::QuickModel {
            model: "Mini".into(),
        });
        r.observe(&warning);
        r.observe(&Frame::Start {
            run_id: "r1".into(),
            session_id: "s1".into(),
            conversation_id: WireId::Number(1),
            user_message_id: WireId::Number(2),
        });
        assert!(!r.has_content());

        // A message is taken in before anything is written: the next answer
        // is the first.
        let first = r.split();
        assert!(!first.has_content());
        r.rejoin(first);
        let first = r.split();
        assert_eq!(kinds(&first), ["run"]);
        r.observe(&Frame::Token { delta: "Hi".into() });
        assert!(r.has_content());
        let first = r.split();
        assert_eq!(kinds(&first), ["quick_model", "notice", "run"]);
        assert_eq!(kinds(&r), ["run"]);

        r.observe(&warning);
        assert!(r.has_content(), "said of this answer");
    }
}
