//! The side channel a rendering tool's payload travels on (the web's
//! `services/agent/viz_sink.py`).
//!
//! A chart tool has two audiences: the model wants one line saying the
//! chart was drawn, the browser wants every candle. So the tool returns the
//! line and leaves the frame here, and the run drains the sink after each
//! successful tool call, sending what it holds as frames. Charting five
//! hundred candles costs the conversation one sentence.
//!
//! Every rendering tier travels this way: `viz` charts and cards, `ui`
//! markup from `render_ui`, `chart_command` for the `/charts` chart, `media`
//! of a connector's answer and `mcp_app`, a connector's own page.
//!
//! The sink belongs to one run and is dropped with it; there is no
//! registry keyed by run id to leak. It holds at most
//! [`MAX_SINK_ENTRIES`]: with the run draining it after every tool it holds
//! one entry at a time, and the cap only matters if something forgets to
//! drain, when the oldest is dropped rather than memory growing.
//!
//! It also keeps what the answer has drawn so far: an answer shows at most
//! [`MAX_TURN_CHARTS`] charts and, counted apart so the reads that gathered
//! a comparison leave room for it, [`MAX_TURN_VIEWS`] `show_data` views,
//! [`MAX_TURN_APPS`] pages of connectors, and one card of each read a data
//! tool made (the web's `SnapshotCards`).

use super::frames::Frame;
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// Most renderings one run may leave undrained.
pub const MAX_SINK_ENTRIES: usize = 8;

/// Most charts one answer draws, on screen and in the stored answer alike.
pub const MAX_TURN_CHARTS: usize = 4;

/// The kind of the card a data tool draws of what it read.
pub const SNAPSHOT_KIND: &str = "snapshot";

/// Most `show_data` views one answer draws, on screen and stored alike.
pub const MAX_TURN_VIEWS: usize = 4;

/// Most pages of connectors one answer shows, on screen and stored alike.
pub const MAX_TURN_APPS: usize = 8;

/// The kind of a `show_data` view.
pub const DATA_VIEW_KIND: &str = "data_view";

/// The kind of the card that signs the trader in to a connector.
pub const SIGN_IN_KIND: &str = "connector_sign_in";

/// What an answer's caps count a rendering as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Chart,
    /// A `show_data` view.
    View,
    /// A data tool's card, or one that signs in to a connector.
    Card,
}

impl Counted {
    pub fn of(kind: &str) -> Counted {
        match kind {
            SNAPSHOT_KIND | SIGN_IN_KIND => Counted::Card,
            DATA_VIEW_KIND => Counted::View,
            _ => Counted::Chart,
        }
    }
}

/// One rendering waiting to go out.
#[derive(Debug, Clone)]
struct Entry {
    /// The tool that produced it, for logs only.
    tool: String,
    frame: Frame,
}

/// What one run has waiting to go out, and what it has drawn.
#[derive(Debug, Default)]
struct Drawn {
    queue: VecDeque<Entry>,
    charts: usize,
    views: usize,
    apps: usize,
    /// What the answer has a card of, by [`VizSink::claim_card`]'s key.
    cards: HashSet<String>,
}

impl Drawn {
    /// Count `frame` against its cap, or refuse it once the answer has its
    /// most. A card is counted by what it is of ([`VizSink::claim_card`]).
    fn has_room_for(&mut self, frame: &Frame) -> bool {
        let (shown, most) = match frame {
            Frame::McpApp { .. } => (&mut self.apps, MAX_TURN_APPS),
            Frame::Viz { kind, .. } => match Counted::of(kind) {
                Counted::Chart => (&mut self.charts, MAX_TURN_CHARTS),
                Counted::View => (&mut self.views, MAX_TURN_VIEWS),
                Counted::Card => return true,
            },
            _ => return true,
        };
        if *shown >= most {
            return false;
        }
        *shown += 1;
        true
    }
}

/// A run's sink, shared by every tool the run builds. A surface without one
/// ([`VizSink::none`]) renders nothing, and the tool says so to the model.
#[derive(Debug, Clone, Default)]
pub struct VizSink(Option<Arc<Mutex<Drawn>>>);

impl VizSink {
    /// A fresh sink for one run.
    pub fn new() -> VizSink {
        VizSink(Some(Arc::default()))
    }

    /// No sink: a rendering tool on this surface draws nothing.
    pub fn none() -> VizSink {
        VizSink(None)
    }

    pub fn is_present(&self) -> bool {
        self.0.is_some()
    }

    /// Whether the answer may still draw a chart.
    pub fn chart_room(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|sink| sink.lock().charts < MAX_TURN_CHARTS)
    }

    /// Whether the answer may still show a connector's page.
    pub fn app_room(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|sink| sink.lock().apps < MAX_TURN_APPS)
    }

    /// True when the answer had no card of the read `key` yet; it has one
    /// now. Always false without a sink, which shows no card.
    pub fn claim_card(&self, key: String) -> bool {
        self.0
            .as_ref()
            .is_some_and(|sink| sink.lock().cards.insert(key))
    }

    /// Whether the answer already has a card of the read `key`.
    pub fn has_card(&self, key: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|sink| sink.lock().cards.contains(key))
    }

    /// Queue a chart for the client (a [`Frame::Viz`]). False when there is
    /// no sink or the answer has all its charts, which the tool reports with
    /// [`VizSink::not_drawn`] instead of claiming a chart is on screen.
    pub fn emit(
        &self,
        tool: &str,
        kind: &str,
        spec: Map<String, Value>,
        title: &str,
        source: &str,
    ) -> bool {
        self.emit_frame(
            tool,
            Frame::Viz {
                kind: kind.into(),
                spec,
                title: title.into(),
                source: source.into(),
            },
        )
    }

    /// Queue an already built frame (`ui`, `chart_command`, `viz`).
    pub fn emit_frame(&self, tool: &str, frame: Frame) -> bool {
        let Some(sink) = &self.0 else {
            tracing::warn!(
                "Agent tool {} produced a rendering but the run carries no sink",
                tool
            );
            return false;
        };
        let mut drawn = sink.lock();
        if !drawn.has_room_for(&frame) {
            return false;
        }
        let q = &mut drawn.queue;
        while q.len() >= MAX_SINK_ENTRIES {
            if let Some(dropped) = q.pop_front() {
                tracing::warn!(
                    "Agent viz sink is full; dropping the undrained rendering from {}",
                    dropped.tool
                );
            }
        }
        q.push_back(Entry {
            tool: tool.into(),
            frame,
        });
        true
    }

    /// Take every queued frame, oldest first, emptying the sink.
    pub fn drain(&self) -> Vec<Frame> {
        match &self.0 {
            Some(sink) => sink.lock().queue.drain(..).map(|e| e.frame).collect(),
            None => Vec::new(),
        }
    }

    /// Why a rendering [`VizSink::emit`] refused was not drawn.
    pub fn not_drawn(&self, what: &str, subject: &str) -> String {
        if self.chart_room() {
            no_sink_message(what)
        } else {
            left_out_message(what, subject)
        }
    }

    /// Why a `show_data` view [`VizSink::emit`] refused was not drawn.
    pub fn view_not_drawn(&self, subject: &str) -> String {
        let full = |sink: &Arc<Mutex<Drawn>>| sink.lock().views >= MAX_TURN_VIEWS;
        if self.0.as_ref().is_some_and(full) {
            format!(
                "The view of {subject} is left out: an answer shows at most {MAX_TURN_VIEWS} views."
            )
        } else {
            no_sink_message("view")
        }
    }
}

/// The one line a tool answers with for a rendering the chart cap left out.
pub fn left_out_message(what: &str, subject: &str) -> String {
    format!(
        "The {what} for {subject} is left out: an answer shows at most {MAX_TURN_CHARTS} charts."
    )
}

/// What a rendering tool answers when its payload could not be delivered,
/// so the model does not tell the trader to look at a chart that is not on
/// screen.
fn no_sink_message(what: &str) -> String {
    format!(
        "The {what} could not be delivered to this surface, so nothing was drawn. Answer in prose and do not tell the operator that a {what} is on screen."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_drain_in_order_and_the_sink_empties() {
        let sink = VizSink::new();
        let shared = sink.clone();
        assert!(shared.emit("viz", "candles", Map::new(), "INFY", "history_service"));
        assert!(sink.emit_frame("chart", Frame::ChartCommand { commands: vec![] }));
        let frames = sink.drain();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].wire_type(), "viz");
        assert_eq!(frames[1].wire_type(), "chart_command");
        assert!(sink.drain().is_empty());
    }

    fn view(markup: &str) -> Frame {
        Frame::Ui {
            delta: markup.into(),
            view: String::new(),
            pages: Vec::new(),
        }
    }

    #[test]
    fn an_undrained_sink_keeps_only_the_newest() {
        let sink = VizSink::new();
        for i in 0..(MAX_SINK_ENTRIES + 3) {
            sink.emit_frame("ui", view(&i.to_string()));
        }
        let frames = sink.drain();
        assert_eq!(frames.len(), MAX_SINK_ENTRIES);
        assert_eq!(frames[0], view("3"));
    }

    /// The fifth chart of an answer is left out and said so; a data tool's
    /// card is not a chart and still goes out.
    #[test]
    fn an_answer_shows_four_charts_and_any_card_beside_them() {
        let sink = VizSink::new();
        for i in 0..MAX_TURN_CHARTS {
            assert!(sink.chart_room());
            let title = i.to_string();
            assert!(sink.emit("viz", "candles", Map::new(), &title, "history_service"));
            assert_eq!(sink.drain().len(), 1);
        }
        assert!(!sink.chart_room());
        assert!(!sink.emit("viz", "candles", Map::new(), "INFY", "history_service"));
        assert_eq!(
            sink.not_drawn("chart", "INFY"),
            "The chart for INFY is left out: an answer shows at most 4 charts."
        );
        assert!(sink.emit(
            "market",
            SNAPSHOT_KIND,
            Map::new(),
            "Quote INFY",
            "Quote INFY"
        ));
        assert_eq!(sink.drain().len(), 1);
    }

    /// Views have a cap of their own: four charts leave room for them.
    #[test]
    fn an_answer_shows_four_views_beside_its_charts() {
        let sink = VizSink::new();
        let show = |kind: &str| sink.emit("show_data", kind, Map::new(), "", "");
        for _ in 0..MAX_TURN_CHARTS {
            assert!(show("candles"));
        }
        for _ in 0..MAX_TURN_VIEWS {
            assert!(show(DATA_VIEW_KIND));
        }
        assert!(!show(DATA_VIEW_KIND) && !show("candles") && show(SNAPSHOT_KIND));
        assert_eq!(
            sink.view_not_drawn("r5-kqd (get_quotes get_quotes)"),
            "The view of r5-kqd (get_quotes get_quotes) is left out: an answer shows at most 4 views."
        );
        assert!(VizSink::none()
            .view_not_drawn("x")
            .starts_with("The view could not be delivered to this surface"));
    }

    #[test]
    fn a_read_has_one_card_in_an_answer() {
        let sink = VizSink::new();
        assert!(!sink.has_card("funds"));
        assert!(sink.claim_card("funds".into()));
        assert!(sink.has_card("funds") && sink.clone().has_card("funds"));
        assert!(!sink.claim_card("funds".into()));
        assert!(!VizSink::none().claim_card("funds".into()));
    }

    #[test]
    fn no_sink_draws_nothing_and_says_so() {
        let sink = VizSink::none();
        assert!(!sink.is_present() && VizSink::new().is_present());
        assert!(!sink.emit_frame("ui", view("x")));
        assert!(sink.drain().is_empty());
        assert_eq!(
            no_sink_message("chart"),
            "The chart could not be delivered to this surface, so nothing was drawn. Answer in prose and do not tell the operator that a chart is on screen."
        );
    }
}
