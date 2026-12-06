use super::*;
use serde_json::json;

fn parsed(text: &str) -> Node {
    parse(text.as_bytes(), None).unwrap()
}

/// Desktop: a lone surrogate (half an emoji a browser cut) becomes U+FFFD
/// instead of failing the parse, which would refuse the whole save.
#[test]
fn a_lone_surrogate_is_repaired_and_a_pair_is_kept() {
    let fixed =
        |s: &str| String::from_utf8(repair_lone_surrogates(s.as_bytes()).into_owned()).unwrap();
    assert_eq!(fixed(r#""a \ud83d b""#), r#""a \ufffd b""#);
    assert_eq!(fixed(r#""\ude00""#), r#""\ufffd""#);
    assert_eq!(fixed(r#""\ud83d😀""#), r#""\ufffd😀""#);
    assert_eq!(fixed(r#""😀""#), r#""😀""#);
    // An escaped backslash before "u" is text, not an escape.
    assert_eq!(fixed(r#""\\ud83d""#), r#""\\ud83d""#);
    assert_eq!(fixed(r#""\\\ud83d""#), r#""\\\ufffd""#);
    assert!(matches!(
        repair_lone_surrogates("\"plain \u{20b9}\"".as_bytes()),
        Cow::Borrowed(_)
    ));
    assert_eq!(
        parsed(&fixed(r#""Breakout \ud83d""#)),
        Node::String("Breakout \u{fffd}".into())
    );
    assert_eq!(parse(br#""\ud83d""#, None), Err(ParseError::Malformed));
}

#[test]
fn objects_keep_their_order_and_a_repeated_key_its_first_place_and_last_value() {
    let n = parsed(r#"{"b":1,"a":2,"b":3}"#);
    assert_eq!(
        n,
        Node::Object(vec![
            ("b".into(), Node::Number(3.into())),
            ("a".into(), Node::Number(2.into()))
        ])
    );
    // Past the indexed size too.
    let mut text: Vec<String> = (0..40).map(|i| format!("\"k{}\":{}", i, i)).collect();
    text.push("\"k3\":99".into());
    let n = parsed(&format!("{{{}}}", text.join(",")));
    assert_eq!(n.len(), 40);
    assert_eq!(n.get("k3"), Some(&Node::Number(99.into())));
    assert_eq!(n.as_object().unwrap()[3].0, "k3");
}

#[test]
fn the_budget_counts_every_value_and_refuses_one_more() {
    // Root, the list, three numbers: five values.
    assert!(parse(br#"{"a":[1,2,3]}"#, Some(5)).is_ok());
    assert_eq!(
        parse(br#"{"a":[1,2,3]}"#, Some(4)),
        Err(ParseError::TooLarge)
    );
}

#[test]
fn nesting_past_127_levels_and_trailing_text_are_malformed() {
    let deep = format!("{}{}", "[".repeat(127), "]".repeat(127));
    assert!(parse(deep.as_bytes(), None).is_ok());
    let deeper = format!("{}{}", "[".repeat(128), "]".repeat(128));
    assert_eq!(parse(deeper.as_bytes(), None), Err(ParseError::Malformed));
    assert_eq!(parse(b"{} x", None), Err(ParseError::Malformed));
    assert_eq!(parse(b"\xef\xbb\xbf{}", None), Err(ParseError::Malformed));
}

/// Web test_canonical_json_is_ordered_compact_and_ascii
#[test]
fn canonical_text_is_ordered_compact_and_ascii() {
    let one = parsed(r#"{"b":1,"a":{"y":[1,2],"x":"₹ 😀 \u007f é"}}"#);
    let two = parsed(r#"{"a":{"x":"₹ 😀 \u007f é","y":[1,2]},"b":1}"#);
    assert_eq!(canonical(&one), canonical(&two));
    assert_eq!(
        canonical(&one),
        r#"{"a":{"x":"\u20b9 \ud83d\ude00 \u007f \u00e9","y":[1,2]},"b":1}"#
    );
    assert_eq!(
        canonical(&parsed(r#""q\"\\\n\t\u0001""#)),
        r#""q\"\\\n\t\u0001""#
    );
    // The same text for a serde_json value (its map sorts too).
    assert_eq!(
        canonical(&json!({"b": 1, "a": "é"})),
        r#"{"a":"\u00e9","b":1}"#
    );
    // Numbers as stored: integers as written, floats in their shortest
    // form, an exponent as Python writes it from 1e16 up. `-0` is
    // serde_json's float -0.0 where Python reads the integer 0; no browser
    // writes it (`JSON.stringify(-0)` is `0`).
    assert_eq!(
        canonical(&parsed("[26120,3010.5,1.0,12345678.0,-0,1e16]")),
        "[26120,3010.5,1.0,12345678.0,-0.0,1e+16]"
    );
    assert_eq!(text("NSE:M%26M"), "\"NSE:M%26M\"");
}

#[test]
fn integers_are_told_from_floats_and_bools() {
    assert_eq!(parsed("2").as_int(), Some(2));
    assert_eq!(parsed("2.0").as_int(), None);
    assert_eq!(parsed("true").as_int(), None);
    assert_eq!(parsed("-1").as_int(), Some(-1));
}
