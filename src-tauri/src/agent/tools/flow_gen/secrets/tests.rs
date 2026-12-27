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
        ("totpnl", "12500.75"),
        ("pepper_price", "52000"),
    ] {
        left_alone(json!({"variableName": name, "operation": "set", "value": value}));
    }
}

/// A file's or a commit's id in an address's path is no key. The same number
/// anywhere else may be one.
#[test]
fn a_hex_id_in_an_addresss_path_is_not_a_key() {
    // Assembled here so the secret scan does not read the source as a key.
    let id = "0123456789abcdef".repeat(2);
    left_alone(json!({
        "url": format!("https://gist.githubusercontent.com/me/{}/raw/{}.json?page=2", id, id)
    }));
    for text in [
        format!("https://example.com/h?k={}", id),
        format!("note {}", id),
        format!("https://example.com/h {}", id),
    ] {
        found_at(json!({"url": text}), "url", &id);
    }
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
