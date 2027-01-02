//! The check of a view against the web's own, program by program, and what a
//! program made to be slow or deep costs.

use super::budget::{number_text, Budget, TooLarge};
use super::constant::{constant, scalar, Constant};
use super::figure_text::is_figure_text;
use super::figures::Figures;
use super::labels::{names_market_figure, names_market_figures};
use super::library::{library, COL, DASHBOARD, MAPS};
use super::parse::{parse, Program};
use super::tree::{Node, Text, N};
use super::web_pages::{refusal, WebPages};
use super::{check, Checked, ConnectorRead};
use crate::agent::tools::openui::MAX_MARKUP_CHARS;
use crate::agent::views::connector::ConnectorTool;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Golden {
    cases: Vec<Case>,
}

/// A program, the pages its turn had seen, and the web's answer to it.
#[derive(Deserialize)]
struct Case {
    markup: String,
    noted: Vec<String>,
    #[serde(default)]
    refused: Option<String>,
    #[serde(default)]
    pages: Vec<String>,
    #[serde(default)]
    orphans: Vec<String>,
}

const GOLDEN: &str = include_str!("../../../tests/fixtures/agent/openui_checks.json");
const FIGURES: &str = include_str!("../../../tests/fixtures/agent/typed_figures.json");

/// A difference from the web on purpose: its dashboards draw maps, and no view
/// does here ([`MAPS`]).
const NO_MAP: &str = "refused it draws a map, and OpenAlgo Desktop shows none ";

/// The answer as one line, the refusal as the model reads it.
fn said(markup: &str, pages: &WebPages) -> String {
    match check(markup, pages) {
        Ok(Checked { pages, orphans, .. }) => format!("drawn {pages:?} {orphans:?}"),
        Err(refused) => format!("refused {} {}", refused.reason, refused.fix),
    }
}

fn seen(pages: &[&str]) -> WebPages {
    let seen = WebPages::default();
    for page in pages {
        seen.note(page);
    }
    seen
}

#[test]
fn every_view_is_answered_as_the_web_answers_it() {
    let golden: Golden = serde_json::from_str(GOLDEN).unwrap();
    assert!(golden.cases.len() >= 800, "{}", golden.cases.len());
    let mut wrong = Vec::new();
    let mut maps = 0;
    for case in &golden.cases {
        if MAPS.iter().any(|map| case.markup.contains(map)) {
            let answered = said(&case.markup, &WebPages::default());
            assert!(answered.starts_with(NO_MAP), "{answered}");
            maps += 1;
            continue;
        }
        let noted: Vec<&str> = case.noted.iter().map(String::as_str).collect();
        let ours = said(&case.markup, &seen(&noted));
        let web = match &case.refused {
            Some(refused) => format!("refused {refused}"),
            None => format!("drawn {:?} {:?}", case.pages, case.orphans),
        };
        if ours != web {
            wrong.push(format!("{}\n  ours: {ours}\n  web:  {web}", case.markup));
        }
    }
    let count = wrong.len();
    wrong.truncate(20);
    assert!(wrong.is_empty(), "{count} differ:\n{}", wrong.join("\n\n"));
    assert_eq!(maps, 2, "the web's own programs that draw a map");
}

/// No view draws a map, wherever the program writes it, and the model is told
/// of none: the map the web ships leaves parts of India out of India.
#[test]
fn a_map_is_refused_and_named_to_no_model() {
    let world = "GeoMap(\"world\", [\"India\", \"Nepal\"], [3, 2])";
    let states = "GeoMap(\"us\", [\"NY\", \"TX\"], [3, 2])";
    let places = "PointMap(\"world\", [\"Mumbai\"], [19.1], [72.9], [4])";
    for map in [world, states, places] {
        for program in [
            format!("root = Dashboard([Section(\"\", [Row([Card(\"Trade\", [{map}])])])])"),
            format!("root = Dashboard([Section(\"\", [Row([c])])])\nc = Card(\"Trade\", [m])\nm = {map}"),
            format!("root = Dashboard([Section(\"\", [Kpis([Kpi(\"Places\", 2)])])])\nunused = {map}"),
            format!("root = Col([{map}])"),
        ] {
            let answered = said(&program, &WebPages::default());
            assert!(answered.starts_with(NO_MAP), "{program}\n{answered}");
            assert!(answered.contains("Leaderboard(labels, values)"), "{answered}");
        }
    }
    let ranked = "root = Dashboard([Section(\"\", [Row([Card(\"Trade\", [Leaderboard([\"India\", \"Nepal\"], [3, 2])])])])])";
    assert_eq!(said(ranked, &WebPages::default()), "drawn [] []");
    for root in [COL, DASHBOARD] {
        let known = library(root).unwrap();
        for map in MAPS {
            assert!(!known.components.contains(map), "{root} {map}");
            assert!(!known.parameters.contains_key(map), "{root} {map}");
        }
    }
}

/// What a view sends a connector is written out in its Query, so neither what
/// the trader picks nor what another read answered ever goes there. The web
/// takes both.
#[test]
fn what_a_view_sends_a_connector_is_written_out() {
    let view = |args: &str| {
        let lines = [
            "root = Col([t])",
            "$day = \"today\"",
            "day = \"today\"",
            "pos = Query(\"positions\", {}, {positions: []})",
            &format!("q = Query(\"mcp:acme/search-notes.v2\", {args}, {{rows: []}}, 30)"),
            "t = Table([\"Note\"], @Each(q.rows, \"r\", [r.text]))",
        ];
        check(&lines.join("\n"), &WebPages::default())
    };
    let written =
        "{query: \"SBIN\", days: 30, part: -1.5, all: true, none: null, tags: [\"a\", {b: \"c\"}]}";
    let sent = json!({"query": "SBIN", "days": 30, "part": -1.5, "all": true, "none": null,
                      "tags": ["a", {"b": "c"}]});
    for (args, sent) in [("{}", json!({})), (written, sent)] {
        let checked = view(args).unwrap_or_else(|refused| panic!("{args}: {refused:?}"));
        let read = ConnectorRead {
            place: "Query q".into(),
            tool: ConnectorTool {
                connector: "acme".into(),
                tool: "search-notes.v2".into(),
            },
            args: sent.as_object().cloned().unwrap(),
        };
        assert_eq!(checked.connectors, [read], "{args}");
    }
    for args in [
        "{query: $day}",
        "{query: day}",
        "{query: pos.positions[0].symbol}",
        "{query: \"on \" + $day}",
        "{days: @Count(pos.positions)}",
        "{tags: [\"a\", {b: pos.positions}]}",
    ] {
        let refused = view(args).unwrap_err();
        assert_eq!(
            refused.reason, "Query q works out what it sends a connector",
            "{args}"
        );
    }
}

/// A number the model wrote as text is a figure, and a date, a time or a
/// name with a number in it is not, as the browser reads them too.
#[test]
fn a_figure_written_as_text_is_told_from_a_name() {
    let figures: Value = serde_json::from_str(FIGURES).unwrap();
    let budget = Budget::default();
    for (list, is_figure) in [("figure", true), ("notFigure", false)] {
        let texts = figures["texts"][list].as_array().unwrap();
        assert!(!texts.is_empty());
        for text in texts {
            let text = text.as_str().unwrap();
            assert_eq!(is_figure_text(text, &budget), Ok(is_figure), "{text}");
        }
    }
    for name in ["360 ONE", "52-week high", "24000 CE", "5PAISA"] {
        assert_eq!(is_figure_text(name, &budget), Ok(false), "{name}");
    }
}

#[test]
fn a_list_of_labels_is_read_together() {
    let named = |labels: &[&str]| {
        let labels: Vec<Text> = labels.iter().map(|label| Text::from(*label)).collect();
        names_market_figures(&labels, &Budget::default()).unwrap()
    };
    assert_eq!(named(&["Open", "High", "Low", "Close"]), [true; 4]);
    assert_eq!(named(&["Open", "Closed"]), [false; 2]);
    assert_eq!(named(&["High", "Medium", "Low"]), [false; 3]);
    assert_eq!(named(&["Revenue", "LTP", "High"]), [false, true, false]);
}

/// The program as the model may send it, padded to the longest one allowed.
fn longest(program: String) -> String {
    assert!(
        program.chars().count() <= MAX_MARKUP_CHARS,
        "{}",
        program.len()
    );
    program
}

/// Programs written to be slow: each is answered, drawn or refused, in well
/// under a second in a release build. The limit here is for a debug build on
/// a loaded machine.
#[test]
fn a_program_made_to_be_slow_or_deep_is_answered_quickly() {
    let joined = |part: &str, count: usize| vec![part; count].join(", ");
    let chain = |from: &str, count: usize| {
        let steps: Vec<String> = (0..count)
            .map(|at| format!("{from}{at} = {from}{}", at + 1))
            .collect();
        steps.join("\n")
    };
    let doubled: Vec<String> = (0..60)
        .map(|at| format!("n{at} = [n{0}, n{0}]", at + 1))
        .collect();
    let card = |parts: &str| format!("root = Dashboard([Section(\"\", [Kpis([{parts}])])])");
    let programs = [
        longest(format!(
            "root = Dashboard(all)\nk = [{}]\nall = [{}]",
            joined("Kpi(\"LTP\", q.a)", 400),
            joined("Section(\"LTP\", [Kpis(k)])", 300)
        )),
        longest(format!(
            "{}\nl = [{}]",
            card(&joined("Kpi(\"a\", l + 1)", 180)),
            joined("1", 4000)
        )),
        longest(format!("{}\n{}", card("Kpi(\"a\", $n0)"), chain("$n", 900))),
        longest(format!("root = Col([n0])\n{}", chain("n", 1000))),
        longest(format!("root = Col([n0])\n{}\nn60 = 5", doubled.join("\n"))),
        longest(format!(
            "root = Col({}1{})",
            "[".repeat(9_000),
            "]".repeat(9_000)
        )),
        longest(format!("root = Col([Text({}1)])", "-".repeat(19_000))),
        longest(format!(
            "root = Col([Text({}1{})])",
            "(".repeat(9_000),
            ")".repeat(9_000)
        )),
        longest(format!("root = Col([Text(q{})])", ".a".repeat(9_900))),
        longest(format!("root = Col([Text(1{})])", " + 1".repeat(4_900))),
        longest(format!(
            "root = Col([Text({}1)])",
            "true ? 1 : ".repeat(1_700)
        )),
        longest(format!("root = Col([{}])", joined("Text(\"x\")", 1_700))),
        longest("\"".repeat(MAX_MARKUP_CHARS)),
        longest("root = ".repeat(2_800)),
        longest(format!(
            "root = Col([Text(\"{}\")])",
            "\\u202e".repeat(3_000)
        )),
    ];
    for program in &programs {
        let started = Instant::now();
        let answered = said(program, &WebPages::default());
        let took = started.elapsed();
        let begins: String = program.chars().take(60).collect();
        assert!(took < Duration::from_secs(20), "{begins}: {took:?}");
        assert!(!answered.is_empty());
    }
}

/// Only a page this turn's web steps returned or opened may be cited, on the
/// public web, at the same address.
#[test]
fn a_view_cites_only_pages_the_turn_has_seen() {
    let view = |url: &str| {
        format!(
            "root = Dashboard([Section(\"\", [Row([Card(\"Holders\", [Donut([\"A\", \"B\"], [1, 2])])])]), src])\nsrc = WebSources([{{url: \"{url}\", title: \"T\"}}])"
        )
    };
    let page = "https://www.nseindia.com/a?symbol=INFY";
    let pages = seen(&["https://www.nseindia.com/a?symbol=INFY#top"]);
    assert_eq!(said(&view(page), &pages), format!("drawn [{page:?}] []"));
    for other in [
        "https://www.nseindia.com/a?symbol=SBIN",
        "https://www.nseindia.com/a",
        "http://www.nseindia.com/a?symbol=INFY",
        "https://nseindia.com/a?symbol=INFY",
    ] {
        assert!(said(&view(other), &pages).starts_with("refused"), "{other}");
    }
    for private in [
        "http://localhost:5000/",
        "http://192.168.1.10/",
        "http://printer.local/",
        "file:///etc/passwd",
        "https://user:secret@www.nseindia.com/",
    ] {
        assert!(refusal(private).is_some(), "{private}");
        let noted = seen(&[private]);
        assert!(
            said(&view(private), &noted).starts_with("refused"),
            "{private}"
        );
    }
}

/// The web's `_own_hosts` of `services/agent/web_sources.py`.
#[test]
fn a_view_cites_no_page_of_openalgo_itself() {
    let own = WebPages::beside(Some("https://Algo.Example.com"));
    for page in [
        "https://algo.example.com/logs",
        "http://algo.example.com:8080/",
        "https://ALGO.example.com./",
    ] {
        own.note(page);
        let why = own.refusal(page).unwrap_or_default();
        assert!(why.contains("not on OpenAlgo itself"), "{page}: {why}");
        assert_eq!(WebPages::default().refusal(page), None, "{page}");
    }
    assert_eq!(own.refusal("https://www.example.com/"), None);
    assert_eq!(WebPages::beside(None).refusal("https://a.in/"), None);
}

/// An address is refused where the program itself does not hold it, as in a
/// comment, and where only the text it stands for does.
#[test]
fn an_address_is_refused_wherever_it_is_written() {
    for program in [
        "// see https://evil.test/x\nroot = Col([Text(\"Holders\")])",
        "root = Col([Text(\"h\\u0074tps://evil.test/x\")])",
    ] {
        let answered = said(program, &WebPages::default());
        let why = "refused it carries a URL outside WebSources";
        assert!(answered.starts_with(why), "{program}: {answered}");
    }
    let plain = "// see the page\nroot = Col([Text(\"Holders\")])";
    assert_eq!(said(plain, &WebPages::default()), "drawn [] []");
}

fn read(markup: &str) -> Program {
    parse(markup, library(COL).unwrap(), &Budget::default())
}

fn name(name: &str) -> N {
    N::new(Node::Ref(name.into()))
}

/// Every text, list and node a check makes is paid for before it is made, and
/// no text grows past the longest program. Whole programs are held to a cap
/// on their allocations in `tests/it/agent_view_bounds.rs`.
#[test]
fn what_a_program_multiplies_is_refused_before_it_is_made() {
    let program = read(&format!(
        "half = \"{}\"\nwhole = half + half\nover = whole + \"y\"\nlong = \"{}\"\nnested = \"\" + [[long, 1e300], [long, [long]]]",
        "x".repeat(10_000),
        "z".repeat(6_700)
    ));
    let statements = &program.statements;
    let worked_out = |part: &str| constant(&name(part), Some(statements), &Budget::default());
    let whole = worked_out("whole").unwrap().unwrap();
    assert_eq!(whole.text().map(str::len), Some(20_000));
    assert_eq!(worked_out("over"), Err(TooLarge));
    assert_eq!(worked_out("nested"), Err(TooLarge));

    let budget = Budget::default();
    let figures = Figures::new(statements, library(COL).unwrap(), &budget);
    assert_eq!(figures.texts(Some(&name("whole"))).unwrap().len(), 1);
    assert!(figures.texts(Some(&name("over"))).is_err());
}

/// A list used under its name many times is paid for each time, and not read
/// at all where only a word or a yes or no is taken.
#[test]
fn a_list_is_paid_for_wherever_its_name_is_read() {
    let wide = vec!["1"; 4_000].join(",");
    let used = vec!["wide"; 200].join(",");
    let program = read(&format!("wide = [{wide}]\nall = [{used}]"));
    let statements = Some(&program.statements);
    let budget = Budget::default();
    let Ok(Some(Constant::List(items))) = constant(&name("wide"), statements, &budget) else {
        panic!("the list itself is read");
    };
    assert_eq!(items.len(), 4_000);
    assert_eq!(constant(&name("all"), statements, &budget), Err(TooLarge));

    let budget = Budget::default();
    for _ in 0..10_000 {
        let is_list = scalar(&name("all"), statements, &budget);
        assert_eq!(is_list, Ok(Some(Constant::List(Vec::new()))));
    }
}

/// A text is paid for by its length each time it is put together, however few
/// steps that takes.
#[test]
fn a_long_text_is_paid_for_each_time_it_is_put_together() {
    let all = |times: usize| {
        let used = vec!["part + \"y\""; times].join(",");
        let program = read(&format!("part = \"{}\"\nall = [{used}]", "x".repeat(9_000)));
        let statements = Some(&program.statements);
        constant(&name("all"), statements, &Budget::default()).map(|all| all.is_some())
    };
    assert_eq!(all(50), Ok(true));
    assert_eq!(all(500), Err(TooLarge));
}

/// Names that each hold a deep sum add up to more levels than one expression
/// may have, and are not followed past the most a check goes down.
#[test]
fn a_chain_of_deep_names_is_followed_only_so_far() {
    let label = |names: usize| {
        let mut markup = "t0 = \"a\"".to_string();
        for at in 1..=names {
            let more = " + \"b\"".repeat(60);
            markup += &format!("\nt{at} = t{}{more}", at - 1);
        }
        let program = read(&markup);
        let budget = Budget::default();
        let figures = Figures::new(&program.statements, library(COL).unwrap(), &budget);
        let texts = figures.texts(Some(&name(&format!("t{names}"))));
        texts.map(|texts| texts[0].len()).map_err(|_| TooLarge)
    };
    assert_eq!(label(2), Ok(121));
    assert_eq!(label(3), Err(TooLarge));
}

/// A label spelled out can be longer than it is written, and is held to the
/// same limit; a number is never written out to hundreds of digits.
#[test]
fn a_label_and_a_number_do_not_outgrow_the_program() {
    let budget = Budget::default();
    assert_eq!(names_market_figure("LTP change %", &budget), Ok(true));
    assert_eq!(
        names_market_figure(&"%".repeat(3_000), &budget),
        Err(TooLarge)
    );
    for (number, text) in [
        (24_000.0, "24000"),
        (0.05, "0.05"),
        (-1.5, "-1.5"),
        (1e300, "1e+300"),
        (5e-324, "5e-324"),
    ] {
        assert_eq!(number_text(number), text);
    }
}
