//! What the cards and views of an answer read as in a report: the same as the
//! web writes of each stored frame of `tests/fixtures/agent/data_views.json`.

use super::*;
use serde_json::json;

/// Recorded from the web by `scripts/agent/capture_web_views.py`.
const WEB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/data_views.json"
));

fn typed(program: &str) -> Value {
    json!({"type": "ui", "content": program})
}

fn positions(spec: Value) -> Value {
    let mut card = json!({
        "type": "viz", "kind": "snapshot", "title": "Positions",
        "spec": {"read": "positions", "mode": "live", "as_of": 1_765_600_000.0},
    });
    for (name, value) in spec.as_object().unwrap() {
        card["spec"][name] = value.clone();
    }
    card
}

#[test]
fn every_card_and_view_reads_as_the_web_writes_it() {
    let web: Value = serde_json::from_str(WEB).unwrap();
    let cases = web["reports"].as_array().unwrap();
    assert_eq!(cases.len(), 24);
    let mut all = (Vec::new(), Vec::new());
    for case in cases {
        let told = tables_drawn(std::slice::from_ref(&case["frame"]));
        assert_eq!(json!(told), case["texts"], "{}", case["about"]);
        all.0.push(case["frame"].clone());
        all.1.extend(told);
    }
    assert_eq!(tables_drawn(&all.0), all.1, "in the order they were drawn");
}

/// Sandbox figures never read as live, and a card says when it was read.
#[test]
fn a_card_says_when_it_was_read_and_in_which_mode() {
    let data = json!({"positions": [{"symbol": "SBIN", "pnl": 125}]});
    for (mode, title) in [
        ("live", "**Positions, snapshot 13 Dec 2025 09:56 IST**"),
        (
            "analyze",
            "**Positions, Analyzer, snapshot 13 Dec 2025 09:56 IST**",
        ),
    ] {
        let card = positions(json!({"data": data, "mode": mode}));
        let told = tables_drawn(&[card]);
        assert!(told[0].starts_with(title), "{}", told[0]);
    }
}

/// A frame that is none, or is not what it says, costs its own table alone.
#[test]
fn what_cannot_be_read_is_left_out_and_the_rest_is_told() {
    let view = typed("root = Col([t])\nt = Table([\"Qty\"], [[5]])");
    let frames = [
        json!(null),
        json!({"type": "ui"}),
        json!({"type": "viz", "kind": "snapshot", "title": "Funds", "spec": {"read": "funds"}}),
        json!({"type": "viz", "kind": "data_view", "spec": {"table": 1}}),
        json!({"type": "viz", "kind": "snapshot", "spec": {"read": "depth", "data": []}}),
        typed("root = Col([t"),
        typed(&format!(
            "root = Col([t])\nt = {}1{}",
            "(".repeat(900),
            ")".repeat(900)
        )),
        view,
    ];
    let told = tables_drawn(&frames);
    assert_eq!(
        told,
        ["Numbers typed by the assistant:\n\n| Qty |\n|---|\n| 5 |"]
    );
}

/// What a broker, a page or the model put into a cell stays the text it is,
/// and no key goes with it.
#[test]
fn a_cell_makes_no_link_and_holds_no_key() {
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let note = format!("[open](https://www.bad.example) {key}\n| x");
    let card = positions(json!({"data": {"positions": [{"symbol": note, "pnl": 1}]}}));
    let program = format!(
        "root = Col([h, t])\nh = Title({0})\nt = Table([{0}], [[{0}]])",
        json!(note)
    );
    for frame in [card, typed(&program)] {
        let told = tables_drawn(&[frame]).remove(0);
        assert!(!told.contains("abcdefghijkl"), "{told}");
        assert!(!told.contains("](") && !told.contains("://"), "{told}");
        assert!(!told.contains("www.bad"), "{told}");
        let row = told.lines().last().unwrap();
        assert!(
            row.contains(r"\[open\]\(https:\/\/www\.bad.example\)"),
            "{row}"
        );
        assert!(row.contains(r"\[redacted\] \| x"), "{row}");
    }
}

/// What a dashboard shows is worked out as it is drawn, so its cards are
/// named and none of their figures is given.
#[test]
fn a_dashboard_names_its_cards() {
    let card =
        |n: usize| format!("c{n} = Card(\"Card {n} [a](b)\", [Leaderboard([\"SBIN\"], [{n}.5])])");
    for (count, more) in [(2, ""), (9, " and 1 more"), (10, " and 2 more")] {
        let names: Vec<String> = (1..=count).map(|n| format!("c{n}")).collect();
        let cards: Vec<String> = (1..=count).map(card).collect();
        let program = format!(
            "root = Dashboard([Section(\"\", [Row([{}])])])\n{}",
            names.join(", "),
            cards.join("\n")
        );
        let told = tables_drawn(&[typed(&program)]).remove(0);
        let start = r"Only in the view in OpenAlgo: Card 1 \[a\]\(b\), Card 2 \[a\]\(b\)";
        assert!(told.starts_with(start), "{told}");
        assert!(told.ends_with(&format!("{more}.")), "{told}");
        assert!(!told.contains(".5") && !told.contains('\n'), "{told}");
    }
}
