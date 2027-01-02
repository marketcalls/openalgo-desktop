//! What a view writes out beyond the cases that are pinned to the web in
//! `agent::data::drawn`.

use super::*;

fn rows(program: &str) -> Vec<Value> {
    let tables = written(program).tables.into_iter();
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
        written(&program).tables.pop().map(|table| {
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
}

/// A program made to multiply a text without end is given up, and nothing of
/// it is told.
#[test]
fn a_program_made_to_be_large_gives_nothing() {
    let mut program = String::from(
        "root = Col([t, u])\nt = Table([\"Q\"], [[1]])\nu = Table([\"Q\"], [[s7]])\ns0 = \"0123456789\"\n",
    );
    for n in 1..=7 {
        let twenty = vec![format!("s{}", n - 1); 20];
        program.push_str(&format!("s{n} = {}\n", twenty.join(" + ")));
    }
    assert_eq!(written(&program), Written::default());
    assert_eq!(rows(&program.replace("s7", "s1")).len(), 2);
    assert_eq!(written(""), Written::default());
}
