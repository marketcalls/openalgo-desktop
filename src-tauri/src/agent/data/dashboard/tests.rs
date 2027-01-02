//! What a dashboard shows as text, beyond the cases that are pinned to the
//! web in `agent::data::drawn`.

use super::*;
use crate::agent::openui::written::{written, Written};
use serde_json::{json, Value};

/// The loops of a dashboard, with the written figures the library draws: the
/// fixture of `render_ui`'s own check.
const FIGURES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/typed_figures.json"
));

fn told(program: &str) -> DashboardText {
    match written(program) {
        Written::Dashboard(text) => text,
        Written::View(view) => panic!("no dashboard: {view:?}"),
    }
}

/// A dashboard of one card.
fn card(part: &str) -> DashboardText {
    told(&format!(
        "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\nc = Card(\"Now\", [{part}])"
    ))
}

fn only_rows(part: &str) -> Value {
    let mut found = card(part);
    assert_eq!(found.tables.len(), 1, "{part}");
    assert!(found.unread.is_empty(), "{part}");
    found.tables.remove(0).spec["rows"].clone()
}

/// The web's `test_the_report_of_a_saved_view_says_what_the_library_draws`.
#[test]
fn a_loop_over_a_written_list_gives_what_the_library_draws() {
    let fixture: Value = serde_json::from_str(FIGURES).unwrap();
    let mut read = 0;
    for case in fixture["loops"].as_array().unwrap() {
        let program = case["markup"].as_str().unwrap();
        let typed = case["typed"].as_array().unwrap();
        let is_read = program.contains("Query(") || typed.is_empty();
        if is_read || !program.starts_with("root = Dashboard") {
            continue;
        }
        let text = told(program);
        let rows = text
            .tables
            .iter()
            .flat_map(|card| card.spec["rows"].as_array().unwrap());
        let cells = rows.flat_map(|row| row.as_array().unwrap().iter().skip(1));
        let mut cells: Vec<i64> = cells
            .map(|cell| cell.as_str().unwrap().parse().unwrap())
            .collect();
        cells.sort_unstable();
        assert_eq!(json!(cells), case["typed"], "{}", case["name"]);
        assert!(text.unread.is_empty(), "{}", case["name"]);
        read += 1;
    }
    assert!(read >= 5, "{read}");
}

/// Each part is called by its card, and by what it is without one.
#[test]
fn a_part_is_called_by_its_card_or_by_what_it_is() {
    let program = "root = Dashboard([a, b])\n\
                   a = Section(\"\", [Kpis([Kpi(\"Staff\", 4), Kpi(\"Sites\", 2)])])\n\
                   b = Section(\"\", [Card(\"\", [Waterfall([\"A\"], [1]), Stat(1)]), \
                   Card(\"Mix\", [Stat(2), Stat(3)])])";
    let text = told(program);
    let called: Vec<_> = text
        .tables
        .iter()
        .map(|card| (&*card.heading, card.goes_on, &card.called))
        .collect();
    let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        called,
        [
            ("", false, &names(&["Staff", "Sites"])),
            ("", false, &names(&["waterfall"])),
            ("", true, &names(&["stat"])),
            ("Mix", false, &names(&["Mix"])),
            ("Mix", true, &names(&["Mix"])),
        ]
    );
}

/// A link that would close a circle is not drawn, however long the circle.
#[test]
fn a_flow_goes_one_way() {
    let flow = "Flow([\"A\", \"B\", \"C\", \"C\", \"A\", null], [\"B\", \"C\", \"A\", \"D\", \"A\", \"B\"], \
                [1, 2, 3, 4, 5, 6])";
    assert_eq!(
        only_rows(flow),
        json!([["A", "B", "1"], ["B", "C", "2"], ["C", "D", "4"]])
    );
}

/// A search reads a figure as it is written, as it is told and as the screen
/// groups it.
#[test]
fn a_search_finds_a_figure_by_any_of_its_texts() {
    let table = |search: &str| {
        format!(
            "Table([Column(\"N\", [\"A\", \"B\", \"C\"]), Column(\"V\", [1234567, 12, null])], \
             10, false, \"{search}\")"
        )
    };
    for search in ["1234567", "12,34,567", "1,234,567", " a "] {
        assert_eq!(
            only_rows(&table(search)),
            json!([["A", "12,34,567"]]),
            "{search}"
        );
    }
    assert_eq!(
        only_rows(&table("12")),
        json!([["A", "12,34,567"], ["B", "12"]])
    );
}

/// A table of which a column is read cannot say what a search finds.
#[test]
fn a_search_over_a_column_that_is_read_is_not_told() {
    let text = card(
        "Table([Column(\"N\", [\"A\", \"B\"]), Column(\"V\", [5, 6]), Column(\"Open\", $v)], 10, false, \"a\")",
    );
    assert!(text.tables.is_empty());
    assert_eq!(text.unread, ["Now"]);
}
