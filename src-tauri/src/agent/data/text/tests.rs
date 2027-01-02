//! What a view reads as in a chat app and in a report: the same as the web
//! writes of every table of `tests/fixtures/agent/data_views.json`.

use super::*;
use serde_json::json;

/// Recorded from the web by `scripts/agent/capture_web_views.py`.
const WEB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/data_views.json"
));

fn view(table: Value, reason: Value) -> Spec {
    let spec = json!({"table": table, "reason": reason});
    spec.as_object().cloned().unwrap()
}

#[test]
fn every_view_reads_as_the_web_writes_it() {
    let web: Value = serde_json::from_str(WEB).unwrap();
    let cases = web["cases"].as_array().unwrap();
    let mut read = 0;
    for case in cases.iter().filter(|case| case["text"].is_string()) {
        let spec = view(case["table"].clone(), case["drawn"]["reason"].clone());
        let told = format!("{} as {}", case["reads"], case["shape"]);
        assert_eq!(of_view(&spec, "What was read"), case["text"], "{told}");
        let report = markdown_of_view(&spec, "What was read");
        assert_eq!(report, case["markdown"], "{told}");
        read += 1;
    }
    assert_eq!(read, 41);
}

#[test]
fn a_figure_is_grouped_the_indian_way() {
    for (figure, text) in [
        ("0", "0"),
        ("-250", "-250"),
        ("1000", "1,000"),
        ("-1234567.05", "-12,34,567.05"),
        ("123456", "1,23,456"),
        ("1234567890", "1,23,45,67,890"),
        ("1e-05", "1e-05"),
        ("1.5e-07", "1.5e-07"),
        ("nan", "nan"),
    ] {
        assert_eq!(grouped(figure), text);
    }
}

/// The web's `test_a_report_gives_a_bounded_table_and_the_reason`, as a chat
/// app gets it, and a cell that is a line of its own in the read.
#[test]
fn a_long_table_says_how_much_more_there_is() {
    let rows: Vec<Value> = (0..17).map(|i| json!([format!("S{i}"), "a\nb"])).collect();
    let columns = json!([{"key": "symbol", "label": "Symbol"}, {"key": "note"}]);
    let table = json!({
        "columns": columns, "rows": rows, "dropped": 0,
        "cut": "more rows matched than it returned", "hidden": null,
    });
    let text = of_view(&view(table.clone(), json!("it holds no figure")), "");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..2], ["Symbol | note", "S0 | a b"]);
    assert_eq!(
        lines[16..],
        [
            "and 2 more rows",
            "More rows matched than it returned.",
            "Shown as a table: it holds no figure.",
        ]
    );
    // The reason says already what was left out.
    let reason = json!("more rows matched than it returned");
    let text = of_view(&view(table, reason), "");
    assert_eq!(text.matches("matched").count(), 1, "{text}");
}

/// A spec that is none, or is not what it says, shows what can be read of it.
#[test]
fn what_cannot_be_read_is_left_out() {
    assert_eq!(of_view(&Spec::new(), "Funds"), "Funds");
    assert_eq!(markdown_of_view(&Spec::new(), ""), "");
    let broken = json!({"columns": [{"key": "a"}], "rows": [[1, 2], "x", [3]], "parts": [1]});
    assert_eq!(of_view(&view(broken, Value::Null), ""), "a\n3");
}
