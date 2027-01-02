//! What a view writes out beyond the cases that are pinned to the web in
//! `agent::data::drawn`.

use super::*;

fn view(program: &str) -> View {
    match written(program) {
        Written::View(view) => view,
        Written::Dashboard(_) => panic!("a dashboard: {program}"),
    }
}

fn rows(program: &str) -> Vec<Value> {
    let tables = view(program).tables.into_iter();
    tables.map(|table| table["rows"].clone()).collect()
}

/// A loop over a written list draws each item, as the browser does; one over
/// a list that is empty draws none of it (the web writes its rows out once).
#[test]
fn a_loop_gives_what_it_draws() {
    let program = |items: &str| {
        format!(
            "root = Col([@Each(items, \"item\", Table([\"Name\"], [[item.name]]))])\n\
             items = {items}"
        )
    };
    assert_eq!(
        rows(&program("[{name: \"SBIN\"}, {name: \"INFY\"}]")),
        [json!([["SBIN"]]), json!([["INFY"]])]
    );
    let each_row =
        "root = Col([Table([\"Name\", \"Qty\"], @Each(items, \"i\", [Badge(i.name), i.qty]))])\n\
                    items = [{name: \"SBIN\", qty: 5}, {name: \"INFY\", qty: 7}]";
    assert_eq!(rows(each_row), [json!([["SBIN", 5], ["INFY", 7]])]);
    let fixed = |list: &str| {
        format!("root = Col([@Each({list}, \"item\", Table([\"Qty\"], [[5]]))])\nq = Query(\"positions\", {{}}, {{}})")
    };
    assert_eq!(rows(&fixed("[]")), [] as [Value; 0]);
    assert_eq!(rows(&fixed("q.positions")), [] as [Value; 0]);
}

/// Of a list of parts only the one that is named is shown.
#[test]
fn a_part_picked_from_a_list_is_the_only_one_given() {
    let program = "root = Col([parts[1], named.b])\n\
                   parts = [Table([\"A\"], [[1]]), Table([\"B\"], [[2]])]\n\
                   named = {a: Table([\"C\"], [[3]]), b: Table([\"D\"], [[4]])}";
    assert_eq!(rows(program), [json!([[2]]), json!([[4]])]);
}

#[test]
fn a_chart_draws_what_the_browser_picks() {
    let chart = |rest: &str| {
        let data =
            "[{day: \"Mon\", up: 1, note: \"a\", down: 2}, {day: \"Tue\", up: null, down: 3}]";
        let program = format!("root = Col([c])\nc = Chart(\"bar\", {data}{rest})");
        view(&program).tables.pop().map(|table| {
            let heads = table["columns"].as_array().unwrap().iter();
            let heads: Vec<Value> = heads.map(|c| c["label"].clone()).collect();
            (json!(heads), table["rows"].clone())
        })
    };
    assert_eq!(
        chart(""),
        Some((
            json!(["Day", "Up", "Down"]),
            json!([["Mon", 1, 2], ["Tue", null, 3]])
        ))
    );
    assert_eq!(
        chart(", \"up\", [\"down\"], null, false, 200, [\"Falls\"]"),
        Some((json!(["Up", "Falls"]), json!([[1, 2], [null, 3]])))
    );
    assert_eq!(chart(", \"day\", [\"volume\"]"), None);
    let looped = "root = Col([Chart(\"bar\", @Each(items, \"i\", {name: i.name, staff: i.n}))])\n\
                  items = [{name: \"TCS\", n: 5}, {name: \"INFY\", n: 7}]";
    assert_eq!(rows(looped), [json!([["TCS", 5], ["INFY", 7]])]);
}

/// A program made to multiply a text without end is given up, and nothing of
/// it is told.
#[test]
fn a_program_made_to_be_large_gives_nothing() {
    let program = |cell: &str| {
        let mut program = format!(
            "root = Col([t, u])\nt = Table([\"Q\"], [[1]])\nu = Table([\"Q\"], [[{cell}]])\n\
             s0 = \"0123456789\"\n"
        );
        for n in 1..=7 {
            let twenty = vec![format!("s{}", n - 1); 20];
            program.push_str(&format!("s{n} = {}\n", twenty.join(" + ")));
        }
        program
    };
    assert_eq!(view(&program("s7")), View::default());
    assert_eq!(rows(&program("s1")).len(), 2);
    assert_eq!(view(""), View::default());
}

/// The web's `test_a_dashboard_too_large_to_read_leaves_one_line`.
#[test]
fn a_dashboard_too_large_to_read_says_so() {
    let program = "root = Dashboard([lead])\nlead = Section(\"\", [Row([c])])\n\
                   c = Card(\"Now\", [Stat(1), Stat(2), Stat(3)])";
    let read = |steps: usize| {
        let budget = Budget::default();
        budget.spend(600_000 - steps).unwrap();
        match written_within(program, &budget) {
            Written::Dashboard(text) => (text.tables.len(), text.unread),
            Written::View(view) => panic!("{view:?}"),
        }
    };
    assert_eq!(read(100_000), (3, vec![]));
    for steps in [1, 10, 30] {
        let told = (0, vec!["the whole dashboard".to_string()]);
        assert_eq!(read(steps), told, "{steps}");
    }
}

/// A dashboard as long as a program may be, of what a bot draws: it is read
/// whole with half of what one reading may cost.
#[test]
fn the_longest_dashboard_a_bot_writes_is_read_whole() {
    let section = |n: usize| {
        let figures = |from: usize, count: usize| {
            let all = (0..count).map(|at| format!("{}.{}", from + at * 7, at % 10));
            all.collect::<Vec<_>>().join(", ")
        };
        let words = |word: &str, count: usize| {
            let all = (1..=count).map(|at| format!("\"{word} {at}\""));
            all.collect::<Vec<_>>().join(", ")
        };
        format!(
            "s{n} = Section(\"Results of group {n}\", [Kpis([Kpi(\"Revenue\", 63437, \"number\", 61237), \
             Kpi(\"Margin\", 24.5, \"percent\", 22.1), Kpi(\"Staff\", 601546, \"compact\")]), \
             Row([a{n}, b{n}]), c{n}])\n\
             a{n} = Card(\"Revenue by quarter, group {n}\", [TimeSeries(q{n}, \
             [Series(\"Sales\", [{}]), Series(\"Costs\", [{}])], \"bar\")])\n\
             q{n} = [{}]\n\
             b{n} = Card(\"Peers of group {n}\", [Leaderboard([{}], [{}], \"percent\")])\n\
             c{n} = Card(\"All companies of group {n}\", [Table([Column(\"Company\", [{}]), \
             Column(\"Revenue\", [{}], \"number\", null, null, null, \"sum\"), \
             Column(\"Change\", [{}], \"delta\"), Column(\"Margin\", [{}], \"number\", \"percent\")], \
             10, true, \"company\")])\n",
            figures(900, 12),
            figures(700, 12),
            words("Quarter", 12),
            words("Peer", 10),
            figures(3, 10),
            words("Company", 15),
            figures(4_000, 15),
            figures(1, 15),
            figures(12, 15),
        )
    };
    let sections: Vec<String> = (1..=12).map(section).collect();
    let names: Vec<String> = (1..=12).map(|n| format!("s{n}")).collect();
    let program = format!(
        "root = Dashboard([{}])\n{}",
        names.join(", "),
        sections.concat()
    );
    let length = program.chars().count();
    assert!((18_000..=20_000).contains(&length), "{length}");
    let budget = Budget::default();
    budget.spend(300_000).unwrap();
    budget.text(2_000_000).unwrap();
    match written_within(&program, &budget) {
        Written::Dashboard(text) => assert_eq!((text.tables.len(), text.unread), (48, vec![])),
        Written::View(view) => panic!("{view:?}"),
    }
}

/// A chart can name one field as often as its program has room for, over all
/// of its rows.
#[test]
fn a_chart_that_names_a_field_thousands_of_times_gives_nothing() {
    let chart = |rows: usize, named: usize| {
        view(&format!(
            "root = Col([c])\nc = Chart(\"bar\", [{}], \"a\", [{}])",
            vec!["{a:1}"; rows].join(","),
            vec!["\"a\""; named].join(",")
        ))
    };
    assert_eq!(chart(3, 2).tables.len(), 1);
    assert_eq!(chart(450, 1_500), View::default());
}
