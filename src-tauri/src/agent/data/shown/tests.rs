//! Each figure in each format reads as the web writes it, and as the
//! dashboard draws it.

use super::*;
use serde_json::Value;

/// Recorded from the web by `scripts/agent/capture_web_dashboards.py`.
const WEB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/dashboard_texts.json"
));

fn constant(value: &Value) -> Constant {
    match value {
        Value::Null => Constant::Null,
        Value::Bool(flag) => Constant::Flag(*flag),
        Value::Number(number) => Constant::Number(number.as_f64().unwrap()),
        Value::String(text) => Constant::Text(text.as_str().into()),
        Value::Array(items) => Constant::List(items.iter().map(constant).collect()),
        Value::Object(entries) => {
            let entries = entries.iter();
            let entries = entries.map(|(name, value)| (name.as_str().into(), constant(value)));
            Constant::Object(entries.collect())
        }
    }
}

fn constants(values: &Value) -> Vec<Constant> {
    values.as_array().unwrap().iter().map(constant).collect()
}

#[test]
fn every_figure_reads_as_the_web_writes_it() {
    let web: Value = serde_json::from_str(WEB).unwrap();
    let numbers = constants(&web["numbers"]);
    let formats = web["formats"].as_array().unwrap();
    assert_eq!((numbers.len(), formats.len()), (69, 25));
    for case in formats {
        let format = Format::of(&constant(&case["format"])).unwrap_or_default();
        for (number, text) in numbers.iter().zip(case["texts"].as_array().unwrap()) {
            let about = format!("{number:?} as {}", case["format"]);
            assert_eq!(shown(number, &format), *text, "{about}");
        }
    }
}

#[test]
fn a_column_shares_its_decimals_and_a_change_its_sign() {
    let web: Value = serde_json::from_str(WEB).unwrap();
    let lists = web["lists"].as_array().unwrap();
    assert_eq!(lists.len(), 200);
    for case in lists {
        let values = constants(&case["values"]);
        let format = Format::of(&constant(&case["format"]));
        let about = format!("{} as {}", case["values"], case["format"]);
        let changes = shown_changes(&values, format.as_ref());
        assert_eq!(serde_json::json!(changes), case["changes"], "{about}");
        let texts = shown_list(&values, &format.unwrap_or_default());
        assert_eq!(serde_json::json!(texts), case["texts"], "{about}");
    }
}

/// No market has such a figure; one that a program writes is told as it is,
/// and never as a zero or as something else.
#[test]
fn a_figure_past_what_a_decimal_holds_is_written_as_it_is() {
    for (number, text) in [(1e24, "1e+24"), (-1e300, "-1e+300")] {
        for format in [Format::default(), Format::percent()] {
            assert_eq!(shown(&Constant::Number(number), &format), text);
        }
    }
}
