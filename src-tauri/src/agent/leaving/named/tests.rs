use super::super::without_secrets;

/// Each text as it leaves; looked at again it stays as it is.
fn leave(cases: &[(&str, &str)]) {
    for (said, left) in cases {
        assert_eq!(without_secrets(said, ""), *left, "{:?}", said);
        assert_eq!(without_secrets(left, ""), *left, "once is enough");
    }
}

/// Web test/test_agent_report_delivery.py `test_a_key_value_pair_is_masked`.
#[test]
fn what_a_text_calls_a_secret_does_not_leave() {
    leave(&[
        (
            "api_key=abc123 and password: hunter22",
            "api_key=[redacted] and password: [redacted]",
        ),
        (
            "**Password:** hunter22, then",
            "**Password:** [redacted], then",
        ),
        (
            "The **API key**: `hunter22` works",
            "The **API key**: `[redacted]` works",
        ),
        (
            r#"{"enctoken":"abc123","mode":"x"}"#,
            r#"{"enctoken":"[redacted]","mode":"x"}"#,
        ),
        ("pass**word**: hunter22", "password: [redacted]"),
        ("password\u{200b}: hunter22", "password: [redacted]"),
        ("Your TOTP = 123456", "Your TOTP = [redacted]"),
        ("the code is 481920", "the code is [redacted]"),
        (
            "Bearer AB1234 abcdefghijkl is sent",
            "Bearer [redacted] is sent",
        ),
        (
            "https://me:hunter22@example.com/x and https://example.com/@me",
            "https://[redacted]@example.com/x and https://example.com/@me",
        ),
    ]);
}

#[test]
fn a_headers_value_goes_to_the_end_of_its_line_or_its_quote() {
    leave(&[
        (
            "Authorization: Basic abc==\nThen NIFTY.",
            "Authorization: [redacted]\nThen NIFTY.",
        ),
        (
            "**Proxy-Authorization:** Digest a=\"b\", c=d",
            "**Proxy-Authorization:** [redacted]",
        ),
        ("Cookie: sid=abc; csrf=def", "Cookie: [redacted]"),
        ("> Set-Cookie: sid=abc; Path=/", "> Set-Cookie: [redacted]"),
        (
            "-H \"Authorization: Basic abc, d\" -H 'Cookie: a=\"b\"; c=d' then",
            "-H \"Authorization: [redacted]\" -H 'Cookie: [redacted]' then",
        ),
        (
            "Send `Cookie: a=b; c=d` with it",
            "Send `Cookie: [redacted]` with it",
        ),
        (
            r#"{"Authorization": "Basic abc, d", "Host": "x"}"#,
            r#"{"Authorization": "[redacted]", "Host": "x"}"#,
        ),
    ]);
}

#[test]
fn a_value_in_quotes_goes_up_to_the_quote_that_closes_it() {
    leave(&[
        (
            r#""password": "a, b; c", "mode": "x""#,
            r#""password": "[redacted]", "mode": "x""#,
        ),
        ("password='a b;c' then", "password='[redacted]' then"),
        (
            "The password: `a, b` works",
            "The password: `[redacted]` works",
        ),
        (
            r#"{\"password\":\"a, b\",\"mode\":\"x\"}"#,
            r#"{\"password\":\"[redacted]\",\"mode\":\"x\"}"#,
        ),
        (
            r#""password": "a\"b, c", "mode": 1"#,
            r#""password": "[redacted]", "mode": 1"#,
        ),
        ("password: \"a, b c", "password: \"[redacted]"),
    ]);
}

#[test]
fn a_secret_private_or_client_key_is_one_by_its_whole_name() {
    leave(&[(
        "secret_key=abc, private key: def, client-secret: ghi",
        "secret_key=[redacted], private key: [redacted], client-secret: [redacted]",
    )]);
}

#[test]
fn a_sentence_that_tells_a_password_is_read_too() {
    leave(&[
        (
            "Your password is hunter22, he said",
            "Your password is [redacted], he said",
        ),
        ("the MPIN is 1234", "the MPIN is [redacted]"),
        (
            "the passcode is \"correct horse\", he said",
            "the passcode is \"[redacted]\", he said",
        ),
        (
            "The **TOTP** is **123456** now",
            "The **TOTP** is **[redacted]** now",
        ),
    ]);
}

#[test]
fn what_a_trader_wants_to_read_stays() {
    for said in [
        "Your password is safe.",
        "The token is 26000.",
        "Cookie settings: open the page.",
        "Keep your password to yourself.",
        "NIFTY closed at 24,452.30.",
        "Tokens: 1,200 of 4,000 used",
        "| Token | Symbol |\n|---|---|\n| 3045 | SBIN |",
        "https://example.com:8080/a@b",
    ] {
        assert_eq!(without_secrets(said, ""), said);
    }
}
