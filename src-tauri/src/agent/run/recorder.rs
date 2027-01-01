//! One turn's frames folded into the stored answer (the web's
//! `_TurnRecorder`).
//!
//! The prose is the token deltas; each tool call is one timeline entry;
//! everything else beside the prose (notices, errors, a confirmation, up to
//! four charts, four `show_data` views, eight data tool cards and eight views
//! of `render_ui`, the last usage) goes in `notices`, in the order it
//! happened, with the run id last so an edit can forget the run.

use crate::agent::contract::frames::{Frame, Usage};
use crate::agent::contract::viz::{Counted, MAX_TURN_CHARTS, MAX_TURN_VIEWS};
use serde_json::{json, Map, Value};

/// How many data tool cards one stored turn keeps (the web's
/// `MAX_STORED_SNAPSHOTS`), beside its [`MAX_TURN_CHARTS`] charts.
pub const MAX_STORED_SNAPSHOTS: usize = 8;

/// How many views of `render_ui` one stored turn keeps (the web's).
pub const MAX_STORED_VIEWS: usize = 8;

#[derive(Debug, Default)]
pub struct TurnRecorder {
    text: String,
    tools: Vec<Map<String, Value>>,
    notices: Vec<Value>,
    viz: Vec<Value>,
    charts: usize,
    views: usize,
    snapshots: usize,
    drawn: usize,
    usage: Option<Usage>,
    pub run_id: String,
    pub session_id: String,
    pub paused: bool,
}

impl TurnRecorder {
    pub fn observe(&mut self, frame: &Frame) {
        match frame {
            Frame::Token { delta } => self.text.push_str(delta),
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
            Frame::ToolStart { id, name, args } => {
                let mut e = Map::new();
                e.insert("id".into(), json!(id));
                e.insert("name".into(), json!(name));
                e.insert("args".into(), Value::Object(args.clone()));
                self.tools.push(e);
            }
            Frame::ToolEnd {
                id,
                name,
                ok,
                result,
                duration,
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
            }
            Frame::Viz { kind, .. } => {
                let (kept, most) = match Counted::of(kind) {
                    Counted::Chart => (&mut self.charts, MAX_TURN_CHARTS),
                    Counted::View => (&mut self.views, MAX_TURN_VIEWS),
                    Counted::Card => (&mut self.snapshots, MAX_STORED_SNAPSHOTS),
                };
                if *kept < most {
                    *kept += 1;
                    self.viz.push(frame.to_value());
                }
            }
            Frame::Usage(usage) => self.usage = Some(usage.clone()),
            Frame::Notice { .. } | Frame::Error { .. } => self.notices.push(frame.to_value()),
            Frame::Confirm { .. } => {
                self.paused = true;
                self.notices.push(frame.to_value());
            }
            Frame::Reasoning { .. } | Frame::ChartCommand { .. } | Frame::Done { .. } => {}
        }
    }

    pub fn content(&self) -> &str {
        &self.text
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
        let mut entries = self.notices.clone();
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
            },
            Frame::ToolEnd {
                id: "c1".into(),
                name: "get_quote".into(),
                ok: true,
                result: json!("{}"),
                duration: Some(0.5),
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
        assert_eq!(r.content(), "Hello");
        assert_eq!(r.tools().unwrap()[0]["ok"], true);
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
}
