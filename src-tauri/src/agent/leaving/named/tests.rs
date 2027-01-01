use super::super::without_secrets;

/// Each text as it leaves; looked at again it stays as it is.
fn leave(cases: &[(&str, &str)]) {
    for (said, left) in cases {
        assert_eq!(without_secrets(said, ""), *left, "{:?}", said);
        assert_eq!(without_secrets(left, ""), *left, "once is enough");
    }
}

/// Web test/test_agent_report_delivery.py `test_a_key_value_pair_is_masked`,
/// where the line goes on as written.
#[test]
fn after_the_name_of_a_secret_the_line_does_not_leave() {
    leave(&[
        (
            "Before.\napi_key=abc123 and password: hunter22\nAfter.",
            "Before.\napi_key=[redacted]\nAfter.",
        ),
        ("**Password:** hunter22, then", "**Password:** [redacted]"),
        (
            r#"{"enctoken":"abc123","mode":"x"}"#,
            r#"{"enctoken":[redacted]"#,
        ),
        ("pass**word**: hunter22", "password: [redacted]"),
        ("password\u{200b}: hunter22", "password: [redacted]"),
        ("password: ``hunter22``", "password: [redacted]"),
        (
            r#"\\\"password\\\": \\\"hunter22\\\""#,
            r#"\\\"password\\\": [redacted]"#,
        ),
        (
            r#"-H "Authorization: Digest username=\"me\", response=\"abc\"" then"#,
            r#"-H "Authorization: [redacted]"#,
        ),
        (
            "secret_key=abc\nprivate key: def\nclient-secret: ghi",
            "secret_key=[redacted]\nprivate key: [redacted]\nclient-secret: [redacted]",
        ),
        ("the code is 481920", "the code is [redacted]"),
    ]);
}

#[test]
fn a_secret_below_its_name_does_not_leave_either() {
    leave(&[
        (
            "Before.\nPassword:\n```\nhunter22\n```\nAfter.",
            "Before.\nPassword:\n```\n[redacted]\n```\nAfter.",
        ),
        (
            "Password: ```text\nhunter22\n```",
            "Password: ```\n[redacted]\n```",
        ),
        (
            "**Password:**\n\n```text\nhunter22\n```",
            "**Password:**\n\n```\n[redacted]\n```",
        ),
        ("Cookie:\nsid=abc\nAfter.", "Cookie:\n[redacted]\nAfter."),
        (
            "Password:\nMPIN:\n1234\nAfter.",
            "Password:\n[redacted]\n[redacted]\nAfter.",
        ),
        (
            "Password: abc, MPIN:\n1234\nAfter.",
            "Password: [redacted]\n[redacted]\nAfter.",
        ),
        (
            "Your password is\n**hunter22**\nAfter.",
            "Your password is\n[redacted]\nAfter.",
        ),
    ]);
    // An unseen character is no value, and neither is a language word.
    for said in ["Password:\u{200b}\nhunter22", "Password: ```hunter22\n```"] {
        let left = without_secrets(said, "");
        assert!(!left.contains("hunter22"), "{:?}: {}", said, left);
    }
}

/// "The password is" tells one only where a word with a digit, or one in
/// quotes, comes next.
#[test]
fn a_sentence_that_tells_a_password_is_read_too() {
    leave(&[
        (
            "Your password is hunter22, he said",
            "Your password is [redacted]",
        ),
        ("the MPIN is 1234", "the MPIN is [redacted]"),
        (
            "the passcode is \"correct horse\"",
            "the passcode is [redacted]",
        ),
        ("The password is: hunter", "The password is: [redacted]"),
    ]);
}

#[test]
fn an_instruments_token_stays_and_any_other_does_not() {
    for said in [
        "The token is 26000.",
        "**Token:** 26000",
        "token: 26000, NIFTY",
        "token: `26000` is NIFTY",
        r#"{"symbol":"SBIN","token":"3045","lotsize":1}"#,
        "| Symbol | Token | Lot |\n|---|---|---|\n| SBIN | 3045 | 1 |",
        "Tokens: 1,200 of 4,000 used",
    ] {
        assert_eq!(without_secrets(said, ""), said);
    }
    leave(&[
        ("token: 12345678901", "token: [redacted]"),
        ("token: 1234-abcd", "token: [redacted]"),
        ("token: 1234,abcd", "token: [redacted]"),
        ("token: 1234_abcd", "token: [redacted]"),
        ("access_token: 26000", "access_token: [redacted]"),
        (
            "token: 26000, password: hunter22",
            "token: 26000, password: [redacted]",
        ),
    ]);
}

#[test]
fn an_ordinary_sentence_stays() {
    for said in [
        "Your password is safe.",
        "Cookie settings: open the page.",
        "Keep your password to yourself.",
        "NIFTY closed at 24,452.30.",
        "https://example.com:8080/a@b",
    ] {
        assert_eq!(without_secrets(said, ""), said);
    }
}

#[test]
fn a_bearer_token_and_the_sign_in_of_an_address_do_not_leave() {
    leave(&[
        (
            "Bearer AB1234 abcdefghijkl is sent",
            "Bearer [redacted] is sent",
        ),
        ("Bearer token: abc123", "Bearer [redacted] [redacted]"),
        ("The bearer\nof this", "The bearer\nof this"),
        (
            "https://me:hunter22@example.com/x and https://example.com/@me",
            "https://[redacted]@example.com/x and https://example.com/@me",
        ),
    ]);
}
