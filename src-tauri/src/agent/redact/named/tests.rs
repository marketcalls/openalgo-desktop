use super::*;

/// The web's `NAMED_SHAPES` (test/test_agent_redaction.py): a text with `%`
/// where the secret stands, and the secret. Apart, so that the secret scan
/// does not read the source as one. Each is made up, and `susertoken`'s is
/// shorter than the web's, which its length alone would hide.
pub(in crate::agent) const NAMED: &[(&str, &str)] = &[
    ("https://trader:%@broker.example.com/login", "hunter2pass"),
    (
        "https://data.example.com/feed?apikey=%123456&s=1",
        "qwertyuiop",
    ),
    ("password: %!", "Hunter2Hunter2"),
    (r#"{"client_secret": "%"}"#, "abcDEF123456"),
    ("API_KEY_PEPPER=%", "Zq81Lx0pRt5f3c"),
    ("BROKER_API_KEY = '%'", "kite1234abcd"),
    (r#"BROKER_API_SECRET="%""#, "s3cr3tvalue98765"),
    ("BROKER_API_SECRET_MARKET=%", "zxcvbnm123"),
    ("APP_KEY=%", "9f8e7d6c5b4a3928"),
    ("STRIPE_KEY=%", "rk_live_abc123"),
    ("export SESSION_TOKEN=%", "tok_abc123xyz"),
    (r#"$env:BROKER_API_SECRET = "%""#, "s3cr3tvalue98765"),
    (r#"{"BROKER_API_KEY": "%", "port": 5000}"#, "kite1234abcd"),
    ("db_password: %!", "Hunter2Hunter2"),
    ("-H 'X-Api-Key: %'", "abc123456789"),
    ("url: api_key=%&x=1", "secret123456"),
    ("clientSecret: '%'", "abcDEF123456"),
    ("access_token: %", "abcdefgh"),
    ("token=%", "abc123def"),
    ("API_KEY_PEPPER = '%0718293a4b5c6d7e", "a3f1c2d4e5f6"),
    ("access_token: %", "9F86D081884C7D65"),
    ("refresh_token=%", "ABCD1234EFGH5678"),
    ("totp_key: %", "JBSWY3DPEHPK3PXP"),
    ("totp_secret=%", "JBSWY3DPEHPK3PXP"),
    ("TOTP=%", "JBSWY3DPEHPK3PXP"),
    ("Authorization: Basic %d29yZA==", "dXNlcjpwYXNz"),
    (r#"{"Authorization": "token %"}"#, "Zx9kQ2mP"),
    ("Cookie: sid=%; theme=dark", "abc123def456"),
    ("susertoken=%", "6b2f0c1e9a8d7c6b"),
    ("jKey=%", "a1b2c3d4e5f6"),
    (r#"{"session_token": "%"}"#, "s3ss10nVal"),
    ("auth_token=%", "Au7hT0kenX"),
    ("usertoken: %", "U5erT0ken99"),
    (r#""jwtToken": "%""#, "Jw7T0kenValue"),
    ("feed_token=%", "F33dT0ken12"),
    ("enctoken=%", "En7T0kenValue"),
    ("x-session-token: %", "Xs3ss10nT0k"),
    ("token: %", "99926000"),
    ("token: %", "BANKNIFTY"),
    ("pass: %", "hunter2hunter2"),
    ("mpin=%", "482916"),
];

/// The web's `KEPT`: trading data and ordinary text. Without its
/// `secret_sauce: ...`, which is hidden here: a name with `secret` in it is
/// one.
const KEPT: &[&str] = &[
    "token: NSE_EQ|INE002A01018",
    r#""instrument_token": "NSE_EQ|INE848E01016""#,
    "instrument_token=256265",
    "symboltoken=99926000",
    "fytoken=10100000002885",
    "Upstox instrument_key NSE_FO|45450 token=NSE_FO|45450",
    "NSE:RELIANCE-EQ token 2885",
    r#"{"token": "99926000", "symbol": "NIFTY"}"#,
    "token=99926000 exchange=NSE",
    "{\"token\": \"99926000\",\n  \"tradingsymbol\": \"NIFTY\"}",
    "exchangetoken=12345678",
    "nsesymboltoken=26000000",
    "SourceToken=99926000",
    "underlying_exchange_token=26000000",
    "token_type: Bearer",
    "SESSION_COOKIE_NAME=session",
    r#"{"Authorization": "Bearer {{api_token}}"}"#,
    "token budget: 120000 tokens",
    "max_tokens=4096",
    "next_page_token=CAEaBQoDMTIz",
    "secret sauce: momentum",
    "password reset link sent",
    "ISIN INE002A01018",
    "NIFTY24DEC24500CE BANKNIFTY2412452000PE",
    "orderid=24121400123456ABC",
    "order id 250114000123456",
    "client order id 5f3c9a2bE81d4c7aB9f0e1d2C3b4a5f6",
    "git 3f2b9c1e8d4a4f6b9a2c1e5d7b8c9a0f1e2d3c4b",
    "sha256 47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg",
    "Use api_key=YOUR_KEY_HERE",
    "api_key=$BROKER_API_KEY",
    "primary_key: id",
    "time: 12:30:45",
    "https://example.com/path?symbol=SBIN",
    r#"Get-Content ..\.env"#,
    "The NIFTY 50 rose 1.2% to 24310 today",
    "reliance_industries_quarterly_results_2026_Q3",
    "MyVeryLongClassNameForSomething1",
    "C:/Users/trader/AppData/Local/OpenAlgo/agent_workspaces/bot-3",
];

/// The web's `ADVERSARIAL`, each repeated to a long text.
const AWKWARD: &[&str] = &[
    "abc-",
    "ab.",
    "The trader bought NIFTY at 24500. ",
    "The trader's token is in the vault. ",
    "a:",
    "'a:",
    "-a",
    "x",
    "token:",
    "password=",
    "a_key:",
    "eyJ-",
    "://a:",
    "sk-",
    "Bearer ",
    "token: 1\n",
    "key=",
    "instrument_token=1 ",
    "token=abcDEF12 ",
    "Authorization: Basic ",
    "{\"token\": \"99926000\", \"symbol\": \"NIFTY\"}\n",
];

/// `text` with its secret hidden; looked at again it stays as it is.
fn hidden(text: &str) -> String {
    let hidden = hide(text);
    assert_eq!(hide(&hidden), hidden, "once is enough: {:?}", text);
    hidden
}

#[test]
fn a_value_named_as_a_secret_is_hidden() {
    assert_eq!(NAMED.len(), 41);
    for (text, secret) in NAMED {
        for after in ["", "\n", " and more", ", then"] {
            let said = format!("{}{}", text.replacen('%', secret, 1), after);
            let shown = hidden(&said);
            assert!(!shown.contains(secret), "{:?}: {:?}", said, shown);
            assert!(shown.contains(REDACTED), "{:?}: {:?}", said, shown);
        }
    }
}

#[test]
fn trading_data_and_ordinary_text_are_kept() {
    for text in KEPT {
        assert_eq!(hidden(text), *text);
    }
}

/// The ways people and models write one that the web does not read.
#[test]
fn a_secret_is_known_however_its_name_is_written() {
    for (said, shown) in [
        (
            "**Kotak password:** Hunter2!, for the app",
            "**Kotak password:** [redacted], for the app",
        ),
        ("`api_key`: abc123def", "`api_key`: [redacted]"),
        ("API key: abc123", "API key: [redacted]"),
        ("mpin: 1234", "mpin: [redacted]"),
        ("my MPIN is 482916.", "my MPIN is [redacted]."),
        (
            "the password is **hunter22**",
            "the password is **[redacted]**",
        ),
        (
            "password: P@ss,word1 and more",
            "password: [redacted] and more",
        ),
        (
            r#"{\"password\": \"hunter22\", \"q\": 1}"#,
            r#"{\"password\": \"[redacted]\", \"q\": 1}"#,
        ),
        // A quote of its own, one layer of JSON down and two.
        (
            r#"{"password": "ab\"cdefgh", "q": 1}"#,
            r#"{"password": "[redacted]", "q": 1}"#,
        ),
        (
            r#"{\"password\": \"ab\\\"cdefgh\", \"q\": 1}"#,
            r#"{\"password\": \"[redacted]\", \"q\": 1}"#,
        ),
        (
            r#"{"password": "hunter22\\", "q": 1}"#,
            r#"{"password": "[redacted]", "q": 1}"#,
        ),
        ("password: 'ab''cdefgh', q", "password: '[redacted]', q"),
        (
            "password: P@ss,,word1 and more",
            "password: [redacted] and more",
        ),
        ("password: P@ss&(word1", "password: [redacted]"),
        ("password: &Hunter2xyz", "password: [redacted]"),
        (
            r#"["https://e.com/?password=hunter22","SBIN"]"#,
            r#"["https://e.com/?password=[redacted]","SBIN"]"#,
        ),
        (
            "?password=hunter22&&user=me",
            "?password=[redacted]&&user=me",
        ),
        // A line break that is written out.
        (r"a\nmpin=482916", r"a\nmpin=[redacted]"),
        (r"a\r\ntoken: abc123def", r"a\r\ntoken: [redacted]"),
        (r"a\napp_key=abc123def", r"a\napp_key=[redacted]"),
        (r"a\napp key: abc123def", r"a\napp key: [redacted]"),
        (r"a\nMPIN is 482916", r"a\nMPIN is [redacted]"),
        ("{password: hunter22}", "{password: [redacted]}"),
        ("'password' => 'hunter22'", "'password' => '[redacted]'"),
        ("https://me:p@ss@host/x", "https://me:[redacted]@host/x"),
        (
            "Authorization: Digest username=\"me\", response=\"abc\"\nnext",
            "Authorization: [redacted]\nnext",
        ),
        ("token: Bearer abc123def next", "token: [redacted] next"),
    ] {
        assert_eq!(hidden(said), shown);
    }
}

/// What only speaks of a secret, or stands for one, tells nothing.
#[test]
fn what_speaks_of_a_secret_is_kept() {
    for said in [
        "API key: Zerodha sends it by mail",
        "Your password is safe with them",
        "has_api_key: true",
        "api_key=your_api_key",
        "password: {{login.password}}",
        "https://me:{{password}}@host/x",
        "instrument token: 99926000",
        "tokens: 120000",
        "NIFTY KEY: 24500.55 and above",
    ] {
        assert_eq!(hidden(said), said);
    }
}

/// A text of many names is read once, not once for each name in it.
#[test]
fn an_awkward_text_is_read_in_one_pass() {
    for unit in AWKWARD {
        let text = unit.repeat(200_000 / unit.len());
        let started = std::time::Instant::now();
        hide(&text);
        let took = started.elapsed();
        assert!(took.as_secs() < 20, "{:?} took {:?}", unit, took);
    }
}
