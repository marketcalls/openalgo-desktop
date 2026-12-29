use super::*;
use serde_json::json;

/// Where credentials were found in one node carrying `data`, and the node as
/// it is left.
fn search(data: Value) -> (Vec<String>, Value) {
    let mut wf = json!({"nodes": [{"id": "n", "type": "httpRequest", "data": data}]});
    let found = take_out(wf.as_object_mut().unwrap());
    (found, wf["nodes"][0]["data"].clone())
}

/// The one credential in `data` is found at `place` and taken out.
fn found_at(data: Value, place: &str, secret: &str) {
    let (found, left) = search(data.clone());
    assert_eq!(found, [format!("nodes[0].data.{}", place)], "{}", data);
    let left = left.to_string();
    assert!(!left.contains(secret), "{}", left);
    assert!(left.contains(REDACTED), "{}", left);
}

fn left_alone(data: Value) {
    let (found, left) = search(data.clone());
    assert!(found.is_empty(), "{}: {:?}", data, found);
    assert_eq!(left, data);
}

// Assembled here so the secret scan does not read the source as a key.
fn secret() -> String {
    ["hunter", "2pass"].concat()
}

#[test]
fn a_credential_is_found_wherever_it_is_written() {
    let s = secret();
    let random = ["aB3dE5gH7jK9mN1p", "Q3rS5tU7vW9xY1zA", "2bC4dE6fG8h"].concat();
    for (data, place) in [
        (json!({"password": s}), "password"),
        (json!({"body": {"pin": 1, "mpin": 1234}}), "body.mpin"),
        (json!({"variableName": "api_token", "value": s}), "value"),
        (
            json!({"list": [{"name": "secret", "value": s}]}),
            "list[0].value",
        ),
        (json!({"token": s}), "token"),
        (json!({"message": format!("password: {}", s)}), "message"),
        (
            json!({"message": format!("Authorization: Basic {}", s)}),
            "message",
        ),
        (
            json!({"message": format!("Authorization: Bot {}", s)}),
            "message",
        ),
        (
            json!({"message": format!("Cookie: a=1; session={}", s)}),
            "message",
        ),
        (
            json!({"url": format!("https://me:{}@example.com/x", s)}),
            "url",
        ),
        (
            json!({"url": format!("https://example.com/x?a=1&access_token={}", s)}),
            "url",
        ),
        (
            json!({"body": json!({"a": [{"client_secret": s}]}).to_string()}),
            "body.a[0].client_secret",
        ),
        (
            json!({"body": format!("{{\"qty\": {{{{q}}}}, \"password\": \"{}\"}}", s)}),
            "body.password",
        ),
    ] {
        found_at(data, place, &s);
    }
    found_at(
        json!({"headers": {"X-Api-Key": "abc123"}}),
        "headers.X-Api-Key",
        "abc123",
    );
    found_at(json!({"message": random}), "message", &random);
    let (found, _) = search(json!({"password": s, "body": format!("token={}", s)}));
    assert_eq!(found.len(), 2, "every one is taken out: {:?}", found);
}

/// The web's names of a credential, one by one, each as a field's name and
/// in text.
#[test]
fn a_credentials_name_is_known_in_a_field_and_in_text() {
    let s = secret();
    for name in [
        "access_key",
        "app_key",
        "appKey",
        "auth_key",
        "consumer_key",
        "client_key",
        "private_key",
        "session_key",
        "signing_key",
        "Ocp-Apim-Subscription-Key",
        "x-rapidapi-key",
        "apiKey",
        "STRIPE_KEY",
        "pass",
        "db_pass",
        "webhook_secret",
        "clientSecret",
        "userpassword",
        "upwd",
        "jKey",
        "totp",
        "susertoken",
        "jwtToken",
        "admintoken",
        "refresh_token",
        "tokenValue",
    ] {
        found_at(json!({"body": {name: s}}), &format!("body.{}", name), &s);
        for text in [
            format!("user=me&{}={}", name, s),
            format!("{}: {}", name, s),
            format!("https://e.com/h?{}={}", name, s),
            format!("{{\"{}\": \"{}\", \"q\": {{{{q}}}} and more", name, s),
        ] {
            found_at(json!({"body": text}), "body", &s);
        }
    }
}

/// Keys of the common services, by the prefix each publishes.
#[test]
fn a_services_key_is_found_by_its_prefix() {
    for (prefix, rest) in [
        ("AKIA", "IOSFODNN7EXAMPLE"),
        ("ASIA", "IOSFODNN7EXAMPLE"),
        ("xoxb", "-1234567890-abcdefghij"),
        ("AIza", "SyA1234567890abcdefghijklmnopqrstuv"),
        ("glpat", "-abcdefghij1234567890"),
        ("ghp", "_abcdefghij1234567890"),
        ("github", "_pat_abcdefghij1234567890"),
        ("sk", "-abcdefghij1234567890"),
        ("bot123456789", ":AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
    ] {
        let key = [prefix, rest].concat();
        found_at(json!({"body": format!("use {} now", key)}), "body", &key);
        let address = format!("https://example.com/{}/send", key);
        found_at(json!({"url": address}), "url", &key);
    }
}

/// A placeholder excuses only itself.
#[test]
fn a_credential_beside_a_placeholder_is_found() {
    let s = secret();
    for (data, place) in [
        (
            json!({"headers": {"Cookie": format!("session={}; user={{{{user}}}}", s)}}),
            "headers.Cookie",
        ),
        (
            json!({"headers": {"Authorization": format!("Token {}{{{{x}}}}", s)}}),
            "headers.Authorization",
        ),
        (
            json!({"headers": {"Authorization": format!("Basic {}=={{{{x}}}}", s)}}),
            "headers.Authorization",
        ),
        (json!({"password": format!("{{{{x}}}}{}", s)}), "password"),
        (
            json!({"password": format!("{{{{{}{{{{x}}}}", s)}),
            "password",
        ),
        (
            json!({"url": format!("https://me:{}{{{{x}}}}@example.com/x", s)}),
            "url",
        ),
        (
            json!({"url": format!("https://example.com/x?api_key={}{{{{x}}}}", s)}),
            "url",
        ),
        (
            json!({"message": format!("Authorization: Bearer {}{{{{x}}}}", s)}),
            "message",
        ),
    ] {
        found_at(data, place, &s);
    }
}

/// Doubled braces around a credential make no placeholder of it.
#[test]
fn a_credential_between_doubled_braces_is_found() {
    let s = secret();
    // Assembled here so the secret scan does not read the source as a key.
    let key = ["sk", "-abcdefghij1234567890"].concat();
    let amazon = ["AKIA", "IOSFODNN7EXAMPLE"].concat();
    let own = "0123456789abcdef".repeat(4);
    for (data, place, secret) in [
        (
            json!({"headers": {"Authorization": format!("Bearer {{{{{}}}}}", key)}}),
            "headers.Authorization",
            &key,
        ),
        (
            json!({"headers": format!("{{\"Authorization\": \"Bearer {{{{{}}}}}\"}}", key)}),
            "headers.Authorization",
            &key,
        ),
        (
            json!({"message": format!("{{{{ {} }}}}", amazon)}),
            "message",
            &amazon,
        ),
        (
            json!({"body": format!("{{\"q\": {{{{{}}}}}}}", key)}),
            "body.q",
            &key,
        ),
        (
            json!({"body": format!("{{{{\"apikey\": \"{}\", \"symbol\": \"SBIN\"}}}}", own)}),
            "body",
            &own,
        ),
        (
            json!({"body": format!("{{\"apikey\": \"{{{{{}}}}}\"}}", own)}),
            "body.apikey",
            &own,
        ),
        (
            json!({"body": format!("{{{{\"username\": \"me\", \"password\": \"{}\"}}}}", s)}),
            "body",
            &s,
        ),
        (
            json!({"headers": format!("{{{{\"Authorization\": \"Bearer {}\"}}}}", s)}),
            "headers",
            &s,
        ),
        (
            json!({"message": format!("{{{{password={}}}}}", s)}),
            "message",
            &s,
        ),
    ] {
        found_at(data, place, secret);
    }
    for name in [
        "api_token",
        " webhook.data.token ",
        "response[0].access-token",
        "BankNiftyWeeklyStraddleEntryPremiumAt0920Hours",
    ] {
        left_alone(json!({"password": format!("{{{{{}}}}}", name)}));
        left_alone(json!({"body": format!("{{\"password\": {{{{{}}}}}, \"q\": 1}}", name)}));
    }
}

/// The path to a field in a service's answer reads like a key in three long
/// parts. Between braces it is a name; a JWT there is still a key.
#[test]
fn a_long_path_between_doubled_braces_is_a_name() {
    // Assembled here so the secret scan does not read the source as a key.
    let gist = "0123456789abcdef".repeat(2);
    for path in [
        "position_sizing_response_v2.calculated_position.recommended_quantity",
        "nifty_breakout_quote_5min.underlying_quote.last_traded_price",
        "bankNiftyOptionChain.instrumentDetails2.lastTradedPriceValue",
        // The letters a JWT opens with, inside a word.
        "apiKeyJson_response_v2.calculated_position.recommended_quantity",
    ] {
        for data in [
            json!({"quantity": format!("{{{{{}}}}}", path)}),
            json!({"message": format!("LTP {{{{ {} }}}}", path)}),
            json!({"body": format!("{{\"quantity\": {{{{{}}}}}, \"x\": 1}}", path)}),
            json!({"password": format!("{{{{{}}}}}", path)}),
            json!({"url": format!("https://gist.github.com/{{{{{}}}}}/{}", path, gist)}),
        ] {
            left_alone(data);
        }
    }
    let jwt = [
        "eyJ",
        "hbGciOiJIUzI1NiJ9",
        ".eyJ",
        "zdWIiOiIxMjM0NTY3ODkwIn0",
        ".dozjgNryP4J3jVmNHl0w5N",
    ]
    .concat();
    for (data, place) in [
        (json!({"q": format!("{{{{{}}}}}", jwt)}), "q"),
        (
            json!({"message": format!("Bearer {{{{ {} }}}}", jwt)}),
            "message",
        ),
        (
            json!({"body": format!("{{\"q\": {{{{{}}}}}}}", jwt)}),
            "body.q",
        ),
    ] {
        found_at(data, place, &jwt);
    }
}

/// A long random key without a known prefix is found between braces by its
/// many separate numbers. A long name has a few at most.
#[test]
fn a_long_random_key_between_doubled_braces_is_found() {
    // Assembled here so the secret scan does not read the source as a key.
    for key in [
        ["aB3dE5gH7jK9mN1p", "Q3rS5tU7vW9xY1zA", "2bC4dE6fG8h"].concat(),
        ["aB3dE5gH7jK9mN1pQ3r-", "S5tU7vW9xY1zA2bC_4dE6fG8h"].concat(),
    ] {
        for (data, place) in [
            (json!({"password": format!("{{{{{}}}}}", key)}), "password"),
            (
                json!({"headers": {"Authorization": format!("Bearer {{{{{}}}}}", key)}}),
                "headers.Authorization",
            ),
            (
                json!({"body": format!("{{\"q\": {{{{ {} }}}}}}", key)}),
                "body.q",
            ),
            (json!({"message": format!("x{{{{{}}}}}", key)}), "message"),
        ] {
            found_at(data, place, &key);
        }
    }
    for name in [
        "BankNiftyWeeklyStraddleEntryPremiumAt0920Hours",
        "BankNiftyWeeklyStraddleEntry0920Exit1515Lots2Premium",
        "orb_nifty_15min_9_20_ema_50_200_crossover_signal",
    ] {
        left_alone(json!({"message": format!("Premium {{{{{}}}}}", name)}));
        left_alone(json!({"message": format!("{{{{webhook.{}.value}}}}", name)}));
    }
}

/// Doubled braces of any kind leave the JSON around them readable, so a short
/// or nested credential beside them is still found by its place.
#[test]
fn braces_that_hold_no_name_do_not_hide_what_is_beside_them() {
    let s = secret();
    for braces in ["{{a:b}}", "{{ltp * 1.05}}", r#"{{x["y"]}}"#, r"{{a\b}}"] {
        for (text, place, secret) in [
            (
                format!(
                    "{{\"q\": {}, \"password\": {{\"value\": \"{}\"}}}}",
                    braces, s
                ),
                "body.password.value",
                s.as_str(),
            ),
            (
                format!("{{\"q\": {}, \"mpin\": {{\"is\": 1234}}}}", braces),
                "body.mpin.is",
                "1234",
            ),
        ] {
            found_at(json!({"body": text}), place, secret);
        }
        left_alone(json!({"body": format!("{{\"q\": {}, \"n\": 1}}", braces)}));
    }
    // Between the braces themselves, inside JSON.
    let text = format!("{{\"a\": [{{{{\"password\": \"{}\"}}}}]}}", s);
    found_at(json!({"body": text}), "body.a[0]", &s);
}

/// A value a placeholder is only a part of, such as `-{{qty}}`, is read like
/// one it is the whole of.
#[test]
fn a_placeholder_with_more_beside_it_does_not_hide_the_json_around_it() {
    let s = secret();
    for value in [
        "-{{qty}}",
        "- {{qty}}",
        "{{lots}}{{lot_size}}",
        "{{lots}} * {{lot_size}}",
        "{{}}",
        "{{ltp}}5",
        "1.05*{{ltp}}",
        "({{high}} + {{low}}) / 2",
    ] {
        for (field, place, secret) in [
            (r#""mpin": "1234""#.to_string(), "body.mpin", "1234"),
            (r#""mpin": 1234"#.to_string(), "body.mpin", "1234"),
            (
                format!(r#""password": {{"value": "{}"}}"#, s),
                "body.password.value",
                s.as_str(),
            ),
            (
                format!(r#""credentials": {{"user": "me", "word": "{}"}}"#, s),
                "body.credentials.word",
                s.as_str(),
            ),
        ] {
            for text in [
                format!("{{\"x\": {}, {}}}", value, field),
                format!("{{{},\n \"x\":{}\n}}", field, value),
            ] {
                found_at(json!({"body": text}), place, secret);
            }
        }
        let text = format!(
            "{{\"qty\": {}, \"list\": [{}, 2], \"password\": {{\"value\": {{{{p}}}}}}}}",
            value, value
        );
        left_alone(json!({"body": text}));
    }
}

/// These names are a credential's whatever stands under them: no instrument
/// is called an access token.
#[test]
fn an_access_tokens_name_does_not_stand_for_an_instrument() {
    for name in ["access_token", "auth_token", "X-Auth-Token", "jwtToken"] {
        for value in ["ABCDEFGHIJ", "9876543210"] {
            found_at(json!({name: value}), name, value);
            found_at(
                json!({"body": format!("a=1&{}={}", name, value)}),
                "body",
                value,
            );
            let variable = json!({"variableName": name, "operation": "set", "value": value});
            found_at(variable, "value", value);
        }
        left_alone(json!({"variableName": name, "value": "{{login.token}}"}));
        left_alone(json!({"variableName": name, "value": "YOUR_ACCESS_TOKEN"}));
    }
}

/// An index has spaces in its name at some brokers. A login's token has none.
#[test]
fn an_index_under_a_tokens_name_is_data() {
    for index in [
        "NSE_INDEX|Nifty 50",
        "NSE_INDEX|Nifty Bank",
        "NSE_INDEX|India VIX",
        "NSE_INDEX|Nifty Midcap150 Quality 50",
        "BSE_INDEX|SENSEX",
        "NSE_INDEX:Nifty Fin Service",
    ] {
        left_alone(json!({"variableName": "nifty_token", "operation": "set", "value": index}));
        left_alone(json!({"token": index}));
        left_alone(json!({"body": format!("{{\"token\": \"{}\", \"q\": {{{{q}}}}}}", index)}));
        left_alone(json!({"tokens": format!("{}, NSE_EQ|INE002A01018,{}", index, index)}));
        left_alone(json!({"message": format!("Token: {}", index)}));
    }
    let s = secret();
    for value in [
        format!("NSE_INDEX|Nifty 50, {}", s),
        format!("NSE_EQ|Nifty {}", s),
        format!("Nifty {}", s),
    ] {
        found_at(json!({"token": value}), "token", &s);
    }
}

/// An object or a list under a credential's name holds the credential.
#[test]
fn a_credentials_name_reaches_what_is_inside_it() {
    let s = secret();
    for (data, place) in [
        (json!({"password": {"value": s}}), "password.value"),
        (json!({"password": [{"is": [s]}]}), "password[0].is[0]"),
        (
            json!({"credentials": {"user": "me", "pass": s}}),
            "credentials.pass",
        ),
        (
            json!({"credentials": {"user": "me", "word": s}}),
            "credentials.word",
        ),
        (
            json!({"cookies": [{"name": "sid", "value": s}]}),
            "cookies[0].value",
        ),
        (json!({"mpin": {"is": 1234}}), "mpin.is"),
        (
            json!({"body": format!("{{\"password\": {{\"value\": \"{}\"}}, \"q\": {{{{q}}}}}}", s)}),
            "body.password.value",
        ),
    ] {
        let secret = if place == "mpin.is" { "1234" } else { &s };
        found_at(data, place, secret);
    }
    for data in [
        json!({"password": {"value": "{{password}}", "type": "text"}}),
        json!({"credentials": {"user": "trader1", "password": "{{password}}"}}),
        json!({"authorization": {"type": "bearer", "bearer": [{"key": "token", "value": "{{t}}"}]}}),
        json!({"token": {"symbol": "NIFTY24DEC24500CE", "exchange": "NFO", "value": "256265"}}),
    ] {
        left_alone(data);
    }
}

#[test]
fn placeholders_and_ordinary_values_are_left_alone() {
    for data in [
        json!({"headers": "{\"Authorization\": \"Bearer {{ api_token }}\"}"}),
        json!({"headers": {"Authorization": "{{user}}:{{password}}"}}),
        json!({"headers": {"Authorization": "ApiKey {{key}}"}}),
        json!({"headers": {"Cookie": "theme=dark; consent=accepted; session={{session}}"}}),
        json!({"password": "{{pwd}}"}),
        json!({"body": "{\"password\": \"{{pwd}}\", \"qty\": {{q}}}"}),
        json!({"url": "https://{{user}}:{{password}}@example.com/x?api_key={{k}}&token={{t}}"}),
        json!({"message": "Authorization: Bearer {{ api_token }}"}),
        json!({"message": "Authorization: Bearer {{t}}, symbol: {{s}}, strategy: breakout"}),
        json!({"variableName": "api_token", "value": "{{webhook.token}}"}),
        json!({"password": "", "secret": null}),
        json!({"password": "YOUR_PASSWORD", "url": "https://example.com/x?api_key=<your key>"}),
        json!({"token": "2885", "symboltoken": "408065", "maxTokens": 4096}),
        json!({"message": "Stop hit: NIFTY24DEC2624500CE at 145.50, key level 24500"}),
        json!({"message": "Sold ASIANPAINT28MAR26FUT, token: 256265"}),
        json!({"url": "https://example.com/api/v2/orders/NIFTY/CE/Intraday/5minute/notify"}),
        json!({"message": "No password or token is needed for this"}),
        json!({"body": {"next_page_token": "CAUQAAcd7", "period": 14, "damping": 0.75, "highPass": 0.0125}}),
        json!({"label": "ORB_Nifty_Opening_Range_Breakout_15min_v2_2026"}),
        json!({"url": "https://example.com/price?tokenId=bitcoin&x=1"}),
        json!({"message": "{{BankNiftyWeeklyStraddleEntryPremiumAt0920Hours}}"}),
    ] {
        left_alone(data);
    }
}

/// A variable's name is the trader's own: an instrument's token, a count, a
/// flag or a word under one is data. 1.0.15 saved every one of these.
#[test]
fn a_variable_about_a_token_is_data() {
    for (name, value) in [
        ("nifty_token", "26000"),
        ("nifty_token", "NSE:NIFTY50"),
        ("instrumentToken", "256265"),
        ("option_token", "NSE_FO|43919"),
        ("tokenCount", "5"),
        ("tokenFound", "yes"),
        ("tokenStatus", "not found"),
        ("token_ltp", "24500.55"),
        ("token_list", "[256265, 260105]"),
        ("symbol_tokens", "256265,260105"),
        ("token", "NIFTY24DEC24500CE"),
        ("token", "NIFTY24DECFUT"),
        ("token", "RELIANCE"),
        ("token", "360ONE"),
        ("token_day", "2026-12-27"),
        ("rsi_pass", "failed"),
        ("high_pass", "24500.55"),
        ("nifty_token", "nse_cm|26000"),
        ("token_symbol", "Nifty 50"),
        ("token_a", "USDINR28MAR2685.5CE"),
        ("token_time", "2026-12-27T09:15:00"),
        ("token_time", "2026-12-27 09:15:00+05:30"),
        ("rsi_pass", "RSI > 60"),
        ("totpnl", "12500.75"),
        ("pepper_price", "52000"),
    ] {
        left_alone(json!({"variableName": name, "operation": "set", "value": value}));
    }
    // Six digits and a short phrase may be a password.
    for (name, value) in [("first_pass", "123456"), ("db_pass", "hunter 22")] {
        found_at(
            json!({"variableName": name, "value": value}),
            "value",
            value,
        );
    }
}

/// A gist's or a commit's id in the address of a code host is no key. The
/// same number anywhere else may be one, as a webhook's is.
#[test]
fn a_hex_id_is_not_a_key_only_in_a_code_hosts_address() {
    // Assembled here so the secret scan does not read the source as a key.
    let id = "0123456789abcdef".repeat(2);
    let commit = format!("{}01234567", id);
    for address in [
        format!(
            "https://gist.githubusercontent.com/me/{}/raw/symbols.json",
            id
        ),
        format!(
            "https://gist.githubusercontent.com/me/{}/raw/{}/a.csv?p=2",
            id, commit
        ),
        format!(
            "https://raw.githubusercontent.com/me/repo/{}/symbols.csv",
            commit
        ),
        format!("https://GitHub.com/me/repo/commit/{}", commit),
    ] {
        left_alone(json!({"url": address}));
        left_alone(json!({"message": format!("Symbols from {} today", address)}));
    }
    for text in [
        format!("https://example.com/hook/{}", id),
        format!(
            "https://gist.githubusercontent.com.example.com/me/{}/raw",
            id
        ),
        format!("https://github.com@example.com/{}", id),
        format!("https://github.com/me/repo?key={}", commit),
        format!("https://github.com/me/{0}{0}", id),
        format!("https://example.com/h?k={}", id),
        format!("note {}", id),
        format!("https://example.com/h {}", id),
    ] {
        found_at(json!({"url": text}), "url", &id);
    }
}

/// `serde_json` keeps the last of two equal keys; the text that is saved has
/// both.
#[test]
fn a_repeated_key_hides_nothing() {
    let s = secret();
    for (text, place) in [
        (
            format!("{{\"password\": \"{}\", \"password\": \"{{{{y}}}}\"}}", s),
            "body.password[0]",
        ),
        (
            format!(
                "{{\"a\": [1], \"a\": {{\"pass\": \"{}\"}}, \"a\": {{{{q}}}}}}",
                s
            ),
            "body.a[1].pass",
        ),
        (
            format!(
                "{{\"name\": \"password\", \"name\": \"x\", \"value\": \"{}\"}}",
                s
            ),
            "body.value",
        ),
    ] {
        found_at(json!({"body": text}), place, &s);
    }
    left_alone(json!({"body": "{\"qty\": 1, \"qty\": 2.5, \"on\": true, \"low\": -4}"}));
}

/// A key may be the credential itself. Its place is the object's: naming the
/// key would repeat it.
#[test]
fn a_credential_written_as_a_key_is_found() {
    // Assembled here so the secret scan does not read the source as a key.
    let key = ["sk", "-abcdefghij1234567890"].concat();
    found_at(json!({"headers": {&key: "1"}}), "headers", &key);
    found_at(
        json!({"body": json!([{&key: 1}]).to_string()}),
        "body[0]",
        &key,
    );
    let mut wf = json!({"nodes": [{"id": "n", &key: 1}], &key: 1});
    let found = take_out(wf.as_object_mut().unwrap());
    assert_eq!(found, ["workflow", "nodes[0]"]);
    assert!(!wf.to_string().contains(&key), "{}", wf);
}

/// JSON inside other text has its quotes escaped, as in a program's source.
#[test]
fn a_credential_between_escaped_quotes_is_found() {
    let s = secret();
    let body = json!({"password": s}).to_string();
    let source = format!("send({})", json!(body));
    found_at(json!({"code": source}), "code", &s);
    left_alone(json!({"code": source.replace(&s, "{{pwd}}")}));
}

/// The editor's own ids run long and mix letters and digits.
#[test]
fn a_nodes_id_and_connections_are_names_not_values() {
    let id = "placeOrder_1730000000001-condition_1730000000002-true";
    let mut wf = json!({
        "nodes": [{"id": id, "type": "log", "data": {}}],
        "edges": [{"id": id, "source": id, "target": id, "sourceHandle": id}],
    });
    assert!(take_out(wf.as_object_mut().unwrap()).is_empty());
}

/// Every field of the workflow is searched, its name and description too.
#[test]
fn a_credential_outside_the_nodes_is_found() {
    for field in ["name", "description"] {
        let mut wf = json!({"nodes": [], field: format!("token={}", secret())});
        assert_eq!(take_out(wf.as_object_mut().unwrap()), [field]);
        assert_eq!(wf[field], REDACTED);
    }
}
