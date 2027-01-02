//! What the cards and views of an answer read as in a report: the same as the
//! web writes of each stored frame of `tests/fixtures/agent/data_views.json`.

use super::*;
use serde_json::json;

/// Recorded from the web by `scripts/agent/capture_web_views.py`.
const WEB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/data_views.json"
));

/// The same by `scripts/agent/capture_web_dashboards.py`.
const DASHBOARDS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/dashboard_texts.json"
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
    let figures = format!(
        "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\n\
         c = Card({0}, [KeyValues([KeyValue({0}, $n), KeyValue({0}, 5, {{suffix: {0}}})])])\n$n = 1",
        json!(note)
    );
    // Its title, its label, its unit, and the line that names what was read.
    let told = tables_drawn(&[typed(&figures)]).remove(0);
    assert_eq!(told.matches(r"\[redacted\]").count(), 5, "{told}");
    for frame in [card, typed(&program), typed(&figures)] {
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

/// A dashboard of one card.
fn card(title: &str, part: &str) -> String {
    format!(
        "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\n\
         c = Card({}, [{part}])",
        json!(title)
    )
}

/// The report of a dashboard says what its cards show, as the web writes it.
#[test]
fn a_dashboard_reads_as_the_web_writes_it() {
    let web: Value = serde_json::from_str(DASHBOARDS).unwrap();
    let cases = web["programs"].as_array().unwrap();
    assert_eq!(cases.len(), 78);
    for case in cases.iter().filter(|case| case.get("here").is_none()) {
        let program = case["program"].as_str().unwrap();
        let told = tables_drawn(&[typed(program)]);
        assert_eq!(json!(told), case["texts"], "{}", case["about"]);
    }
}

/// A figure that is missing stays missing, where the web's report has a zero
/// for it, and no total is made of nothing.
#[test]
fn a_missing_figure_of_a_dashboard_is_no_zero() {
    let web: Value = serde_json::from_str(DASHBOARDS).unwrap();
    let cases = web["programs"].as_array().unwrap().iter();
    let here = cases.filter(|case| case.get("here").is_some());
    let told = here.map(|case| tables_drawn(&[typed(case["program"].as_str().unwrap())]).remove(0));
    let told: Vec<String> = told.collect();
    let start = "Numbers typed by the assistant:\n\n**Now**\n\n| Label | Value |\n|---|---|\n";
    assert_eq!(
        told,
        [
            format!("{start}| Start | 100 |\n| Sales | - |\n| Costs | -60 |\n| End | 40 |"),
            "Numbers typed by the assistant:\n\n**Now**\n\n| A | B | C |\n|---|---|---|\n\
             | x | - | 1 |\n| Total | - |  |"
                .to_string(),
            format!("{start}| Start | - |\n| Sales | - |\n| End | - |"),
        ]
    );
}

/// A figure that is read is named and never told: not what the read answered,
/// and not what the program writes for it until then, so neither a figure of
/// the account nor a made up one is in the report.
#[test]
fn a_figure_a_dashboard_reads_is_named_and_never_told() {
    let read = "q = Query(\"positions\", {}, {positions: [{symbol: \"SBIN\", pnl: 4711}]})";
    for (part, named) in [
        ("Leaderboard(q.positions.symbol, q.positions.pnl)", "P&L"),
        (
            "KeyValues([KeyValue(\"Open\", q.positions[0].pnl)])",
            "Open in P&L",
        ),
        (
            "KeyValues(@Each(q.positions, \"p\", KeyValue(\"Open\", p.pnl)))",
            "Open in P&L",
        ),
        (
            "KeyValues([KeyValue(\"Open\", @Sum(q.positions.pnl))])",
            "Open in P&L",
        ),
        (
            "KeyValues(@Each(q.positions, \"p\", KeyValue(\"Open\", 4711)))",
            "Open in P&L",
        ),
        (
            "Bars([\"A\"], @Each(q.positions, \"p\", Series(\"Open\", [4711])))",
            "P&L",
        ),
        (
            "Table(@Each(q.positions, \"p\", Column(\"Open\", [4711])))",
            "P&L",
        ),
        (
            "Kpis([Kpi(\"Open\", 4711, null, null, null, null, $n > 1 ? Progress(1) : Progress(2))])\n$n = 1",
            "Open",
        ),
        ("Goal(\"Open\", q.positions[0].pnl, 5000)", "P&L"),
        ("$n > 1 ? Stat(4711) : Stat(4712)\n$n = 2", "P&L"),
        ("Stat($n)\n$n = 4711", "P&L"),
    ] {
        let (part, more) = part.split_once('\n').unwrap_or((part, ""));
        let told = tables_drawn(&[typed(&format!("{}\n{more}\n{read}", card("P&L", part)))]);
        assert_eq!(told, [format!("Only in the view in OpenAlgo: {named}.")]);
    }
}

/// A long dashboard is told up to where there is room, each table whole, and
/// the rest is named. A table under a title that was left out has its own.
#[test]
fn a_long_dashboard_says_what_it_has_no_room_for() {
    let long = |word: &str| vec![word; 475].join(" ");
    let ranking = |label: &str, rows: usize| {
        let labels = vec![format!("\"{label}\""); rows].join(", ");
        format!("Leaderboard([{labels}], [{}])", vec!["7"; rows].join(", "))
    };
    let told = |parts: &[(&str, Vec<String>)]| {
        let names: Vec<String> = (0..parts.len()).map(|n| format!("c{n}")).collect();
        let cards = parts.iter().enumerate().map(|(n, (title, rankings))| {
            format!("c{n} = Card(\"{title}\", [{}])", rankings.join(", "))
        });
        let program = format!(
            "root = Dashboard([Section(\"\", [Row([{}])])])\n{}",
            names.join(", "),
            cards.collect::<Vec<_>>().join("\n")
        );
        tables_drawn(&[typed(&program)]).remove(0)
    };
    let one = ("One", vec![ranking(&long("one"), 1)]);
    let both = told(&[one.clone(), ("Two", vec![ranking(&long("two"), 1)])]);
    assert!(
        both.contains("**Two**") && !both.contains("Only in"),
        "{both}"
    );
    let most = told(&[
        one,
        ("Two", vec![ranking(&long("two"), 2), ranking("B", 1)]),
        ("Three", vec![ranking("C", 1), ranking(&long("six"), 2)]),
        ("Four", vec![ranking(&long("ten"), 2)]),
    ]);
    assert!(most.chars().count() < 5_200, "{most}");
    assert!(most.contains(&long("one")), "{most}");
    assert!(!most.contains("two") && !most.contains("six"), "{most}");
    for (title, label) in [("Two", "B"), ("Three", "C")] {
        let table = format!("**{title}**\n\n| Label | Value |\n|---|---|\n| {label} | 7 |");
        assert!(most.contains(&table), "{most}");
    }
    let end = "\n\nOnly in the view in OpenAlgo: part of Two, part of Three, Four.";
    assert!(most.ends_with(end), "{most}");
    let none = told(&[("One", vec![ranking(&long("one"), 3)])]);
    assert_eq!(none, "Only in the view in OpenAlgo: One.");
}

/// One that is too large to be read takes nothing else out of the report: a
/// line says so in its place.
#[test]
fn a_dashboard_too_large_to_read_leaves_the_rest_of_the_report() {
    let all = vec!["1"; 800].join(", ");
    let large = card("Now", "Table(@Each(l, \"i\", Column(\"a\", n ? l : [i])))")
        + &format!("\nl = [{all}]\nn = true");
    let small = card("Staff", "Stat(51)");
    let told = tables_drawn(&[typed(&small), typed(&large), typed(&small)]);
    assert_eq!(told.len(), 3);
    assert!(told[0].contains("| Value | 51 |"), "{}", told[0]);
    assert_eq!(
        told[1],
        "Only in the view in OpenAlgo: the whole dashboard."
    );
    assert_eq!(told[2], told[0]);
}

/// The names of that line are short, and a key in one is masked before it is
/// cut: half a key would not be known as one.
#[test]
fn a_long_name_is_cut_after_its_keys_are_masked() {
    let key = format!("sk-{}", "abcdefghijkl".repeat(4));
    let title = format!("{} {key} and more", "long".repeat(22));
    let told = tables_drawn(&[typed(&(card(&title, "Stat($n)") + "\n$n = 1"))]).remove(0);
    assert!(!told.contains("abcdef"), "{told}");
    assert!(
        told.ends_with("....") && told.chars().count() < 200,
        "{told}"
    );
}

/// A dashboard of many parts names eight of those that only it shows.
#[test]
fn a_report_names_eight_parts_and_counts_the_others() {
    for (count, more) in [(8, ""), (9, " and 1 more"), (10, " and 2 more")] {
        let parts: Vec<String> = (1..=count)
            .map(|n| format!("KeyValue(\"Part {n} [a](b)\", $n)"))
            .collect();
        let told = tables_drawn(&[typed(&format!(
            "{}\n$n = 1",
            card("", &format!("KeyValues([{}])", parts.join(", ")))
        ))]);
        let told = &told[0];
        let start = r"Only in the view in OpenAlgo: Part 1 \[a\]\(b\), Part 2 \[a\]\(b\)";
        assert!(told.starts_with(start), "{told}");
        assert!(told.ends_with(&format!("{more}.")), "{told}");
    }
}

/// No view of the desktop draws a map, so a report says nothing of one.
#[test]
fn a_map_is_not_told() {
    let program = card("Exports", "GeoMap(\"world\", [\"India\"], [5])");
    assert_eq!(tables_drawn(&[typed(&program)]), [] as [String; 0]);
}
