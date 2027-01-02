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

/// The numbers from 1 to `count` as a list of the program.
fn numbers(count: usize) -> String {
    let all: Vec<String> = (1..=count).map(|n| n.to_string()).collect();
    format!("[{}]", all.join(", "))
}

/// A name stands for its whole list or text wherever it is read, so a program
/// that fits in a message can ask for millions of cells and for gigabytes.
/// Each is refused before that is made; a small one of its kind is told.
#[test]
fn a_short_program_that_asks_for_too_much_is_refused() {
    let chain = |count: usize| {
        let down = |from: usize| (from..from + count).rev().map(|n| n.to_string());
        let list = |from: usize| down(from).collect::<Vec<_>>().join(", ");
        format!("m = [{}]\nk = [{}]", list(1), list(2))
    };
    let (cells, grids) = (
        "Table(@Each(l, \"i\", Column(\"a\", i == 1 ? l : [i])))",
        "@Each(l, \"i\", Heatmap(g, g, g))",
    );
    let unit = "Table([Column(\"a\", l, \"number\", {suffix: t})], 10, true)";
    let search = "Table([Column(\"a\", @Each(l, \"i\", t))], 10, false, \"x\")";
    let stats = "@Each(l, \"i\", Row(@Each(l, \"j\", Stat(j))))";
    // What is drawn, with how many numbers, and how long its text or title is.
    for (about, title, part, count, letters) in [
        ("short columns beside a long one", "Now", cells, 800, 0),
        ("grids that are mostly blank", "Now", grids, 150, 0),
        ("a long unit in every figure", "Now", unit, 1_000, 8_000),
        (
            "a long text in every row that is searched",
            "Now",
            search,
            150,
            4_000,
        ),
        (
            "links that follow one another",
            "Now",
            "Flow(m, k, m)",
            1_000,
            0,
        ),
        ("a table for each pair of numbers", "", stats, 125, 0),
        (
            "a long title over many tables",
            "t",
            "@Each(l, \"i\", Stat(i))",
            300,
            8_000,
        ),
    ] {
        let read = |count: usize, letters: usize| {
            let text = "x".repeat(letters);
            let program = format!(
                "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\n\
                 c = Card({}, [{part}])\nl = {}\ng = {}\nt = \"{text}\"\n{}",
                if title == "t" {
                    "t".into()
                } else {
                    format!("\"{title}\"")
                },
                numbers(count),
                numbers(70),
                chain(if part.starts_with("Flow") { count } else { 1 }),
            );
            assert!(program.chars().count() < 20_000, "{about}");
            told(&program)
        };
        let small = read(3, 20);
        assert!(
            !small.tables.is_empty() && small.unread.is_empty(),
            "{about}"
        );
        let large = read(count, letters);
        assert_eq!(large.unread, ["the whole dashboard"], "{about}");
        assert!(large.tables.is_empty(), "{about}");
    }
}

/// The same for the names of what is not told: a long title is written again
/// for every part under it.
#[test]
fn a_long_title_over_many_parts_that_are_read_is_refused() {
    for part in [
        "@Each(l, \"i\", Stat($n))",
        "KeyValues(@Each(l, \"i\", KeyValue(\"a\", $n)))",
        "KeyValues(@Each(l, \"i\", KeyValue(i, $n)))",
    ] {
        let read = |count: usize, letters: usize| {
            told(&format!(
                "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\n\
                 c = Card(\"{}\", [{part}])\nl = {}\n$n = 1",
                "x".repeat(letters),
                numbers(count)
            ))
        };
        let small = read(3, 2);
        assert!(
            small.unread.iter().all(|name| name.ends_with("xx")),
            "{part}"
        );
        assert_eq!(small.unread.len(), 3, "{part}");
        assert_eq!(read(1_000, 8_000).unread, ["the whole dashboard"], "{part}");
    }
}

/// A long title of a Section stands over each of its headline numbers, and
/// is not written again for those that show nothing.
#[test]
fn a_long_section_of_empty_headline_numbers_costs_nothing() {
    let text = told(&format!(
        "root = Dashboard([lead])\nlead = Section(\"{}\", [@Each(l, \"i\", Kpis([])), \
         Kpis([Kpi(\"Staff\", 4)])])\nl = {}",
        "x".repeat(8_000),
        numbers(1_000)
    ));
    assert_eq!((text.tables.len(), text.unread.len()), (1, 0));
}
