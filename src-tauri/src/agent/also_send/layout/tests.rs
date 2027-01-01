//! Web test/test_agent_chat_markdown.py and the layout half of
//! test_agent_report_delivery.py, in Slack's marks, which WhatsApp shares.

use super::*;
use crate::agent::leaving::without_secrets;

const QUOTES: &str = "The market has closed for the day, so these are today's final figures.

| Symbol | LTP | Change vs prev close | Open | High | Low | Volume |
|---|---|---|---|---|---|---|
| RELIANCE (NSE) | 1,324.90 | -2.20 (-0.17%) | 1,322.10 | 1,326.40 | 1,298.10 | 2,25,20,783 |
| INFY (NSE) | 1,252.80 | +23.90 (+1.94%) | 1,238.00 | 1,258.60 | 1,226.30 | 1,06,00,421 |

RELIANCE closed with only an ask of 1,324.90 (22,911 qty) and no bid.";

const QUOTES_IN_SLACK: &str =
    "The market has closed for the day, so these are today's final figures.

*RELIANCE (NSE)*
LTP: 1,324.90
Change vs prev close:
-2.20 (-0.17%)
Open: 1,322.10
High: 1,326.40
Low: 1,298.10
Volume: 2,25,20,783

*INFY (NSE)*
LTP: 1,252.80
Change vs prev close:
+23.90 (+1.94%)
Open: 1,238.00
High: 1,258.60
Low: 1,226.30
Volume: 1,06,00,421

RELIANCE closed with only an ask of 1,324.90 (22,911 qty) and no bid.";

const FUNDS: &str = "Your live account funds:

| Item | Amount (\u{20b9}) |
|---|---|
| Available cash | 524.29 |
| Collateral | 9.76 |
| Unrealised M2M | 0.00 |
| Realised M2M | -0.01 |
| Utilised debits | 0.01 |

The balance is small, and there is no open P&L.";

const FUNDS_IN_SLACK: &str = "Your live account funds:

```Item            Amount (\u{20b9})
--------------- ----------
Available cash      524.29
Collateral            9.76
Unrealised M2M        0.00
Realised M2M         -0.01
Utilised debits       0.01```

The balance is small, and there is no open P&L.";

const FUNDS_PLAIN: &str = "Your live account funds:

Amount (\u{20b9})
Available cash: 524.29
Collateral: 9.76
Unrealised M2M: 0.00
Realised M2M: -0.01
Utilised debits: 0.01

The balance is small, and there is no open P&L.";

fn all(text: &str, markup: &Markup) -> String {
    messages(text, 100_000, markup).join("\n\n")
}

#[test]
fn a_table_is_aligned_where_it_fits_a_phone_and_lines_where_it_does_not() {
    assert_eq!(all(FUNDS, &SLACK), FUNDS_IN_SLACK);
    assert_eq!(all(FUNDS, &PLAIN), FUNDS_PLAIN);
    assert_eq!(all(QUOTES, &SLACK), QUOTES_IN_SLACK);
    let bare = QUOTES_IN_SLACK
        .replace("*RELIANCE (NSE)*", "RELIANCE (NSE)")
        .replace("*INFY (NSE)*", "INFY (NSE)");
    assert_eq!(all(QUOTES, &PLAIN), bare);
}

#[test]
fn a_line_of_a_phone_is_32_characters() {
    let table =
        |value: &str| format!("| Item | Amount |\n|---|---|\n| Available margin now | {value} |");
    assert_eq!(
        all(&table("1,23,456.78"), &SLACK),
        "```Item                      Amount\n-------------------- -----------\nAvailable margin now 1,23,456.78```"
    );
    assert_eq!(
        all(&table("12,34,567.89"), &SLACK),
        "*Amount*\nAvailable margin now:\n*12,34,567.89*"
    );
}

#[test]
fn cells_keep_what_they_say() {
    let wide = "| Symbol | Qty | Stop loss | Note |
|---|---|---|---|
| **RELIANCE** | 10 | | [chart](https://example.com/r) |
| `NIFTY_25DEC_FUT` | 75 | 24,100 | Trail *after* target<br>Exit by 15:15 |
| | | | |
| TCS | | | |";
    assert_eq!(
        all(wide, &SLACK),
        "*RELIANCE*\nQty: 10\nNote:\nchart (https://example.com/r)\n\n*NIFTY_25DEC_FUT*\nQty: 75\nStop loss: 24,100\nNote:\nTrail _after_ target; Exit by 15:15\n\n*TCS*"
    );
    let narrow = "| Field | Value |
|---|---|
| Order ID | `250101000123` |
| Status | **Rejected** |
| Reason | |
| Exchange | NSE \\| BSE |";
    assert_eq!(
        all(narrow, &PLAIN),
        "Order ID: 250101000123\nStatus: Rejected\nReason: -\nExchange: NSE | BSE"
    );
    assert_eq!(
        all(narrow, &SLACK),
        "```Field    Value\n-------- ------------\nOrder ID 250101000123\nStatus   Rejected\nReason\nExchange NSE | BSE```"
    );
    let signs = "| Name | Qty |\n|---|---|\n| \u{682a}\u{5f0f} | 10 |\n| Cafe\u{301} | 5 |";
    assert_eq!(
        all(signs, &SLACK),
        "```Name Qty\n---- ---\n\u{682a}\u{5f0f}  10\nCafe\u{301}   5```"
    );
    let star = "| Item | Value |\n|---|---|\n| Margin blocked for open orders | 1,000* |";
    assert_eq!(all(star, &SLACK), "Margin blocked for open orders:\n1,000*");
}

#[test]
fn a_header_is_kept_only_when_it_says_something() {
    for (header, heading) in [
        ("| Field | Value |", ""),
        ("| Item | Amount |", "Amount\n"),
        ("| Symbol | LTP |", "Symbol: LTP\n"),
    ] {
        let table = format!("{header}\n|---|---|\n| RELIANCE | 1,324.90 |");
        let expected = format!("{heading}RELIANCE: 1,324.90");
        assert_eq!(all(&table, &PLAIN), expected, "{}", header);
    }
}

#[test]
fn markdown_becomes_the_apps_marks_or_plain_words() {
    for (markdown, slack, plain) in [
        ("**Buy** now", "*Buy* now", "Buy now"),
        ("__Buy__ now", "*Buy* now", "Buy now"),
        ("## Today's plan", "*Today's plan*", "Today's plan"),
        ("# **Summary**", "*Summary*", "Summary"),
        ("An *idea* only", "An _idea_ only", "An idea only"),
        ("An _idea_ only", "An _idea_ only", "An idea only"),
        ("~~1,320~~ 1,327", "~1,320~ 1,327", "1,320 1,327"),
        ("***Stop*** hit", "*_Stop_* hit", "Stop hit"),
        (
            "**Net P&L: _-935.25_**",
            "*Net P&L: _-935.25_*",
            "Net P&L: -935.25",
        ),
        (
            "Run `ltp NIFTY` now",
            "Run `ltp NIFTY` now",
            "Run ltp NIFTY now",
        ),
        // A mark never goes around words that hold it.
        ("``a`b`` ends", "a`b ends", "a`b ends"),
        (
            "See [the docs](https://docs.openalgo.in \"Docs\").",
            "See the docs (https://docs.openalgo.in).",
            "See the docs (https://docs.openalgo.in).",
        ),
        (
            "See <https://openalgo.in>.",
            "See https://openalgo.in.",
            "See https://openalgo.in.",
        ),
        ("![chart](/x.png) 5\\*6", "chart 5*6", "chart 5*6"),
    ] {
        assert_eq!(all(markdown, &SLACK), slack, "{}", markdown);
        assert_eq!(all(markdown, &PLAIN), plain, "{}", markdown);
    }
    let discord = all("**Buy** *now* ~~then~~", &DISCORD);
    assert_eq!(discord, "**Buy** _now_ ~~then~~");
}

#[test]
fn words_that_only_look_like_markdown_are_left_alone() {
    for words in [
        "2*3*4 = 24, and price * qty",
        "snake_case_name and NIFTY_25DEC_FUT",
        "https://example.com/a_b_/c?x=*y*",
        "- first\n* second\n1. third\n> quoted",
        "#hashtag, and Buy | Sell ratio is 1.2",
        "| Symbol | LTP |\n|---|---|\n\nNothing matched.",
        "[] () ![ ]( <a> http:// ** __ ~~ ` \\",
    ] {
        assert_eq!(all(words, &SLACK), words);
        assert_eq!(all(words, &PLAIN), words);
    }
}

#[test]
fn a_code_block_keeps_its_lines_and_drops_its_language() {
    let reply = "Run this:\n\n```python\nimport x\nx.y()\n```";
    assert_eq!(all(reply, &SLACK), "Run this:\n\n```import x\nx.y()```");
    assert_eq!(
        all(reply, &DISCORD),
        "Run this:\n\n```\nimport x\nx.y()\n```"
    );
    assert_eq!(all(reply, &PLAIN), "Run this:\n\nimport x\nx.y()");
    assert_eq!(
        all("~~~\n| a | b |\n|---|---|\n| 1 | 2 |", &PLAIN),
        "| a | b |\n|---|---|\n| 1 | 2 |"
    );
    assert_eq!(all("```", &SLACK), "");
}

/// Between two rows, never inside one, and a block goes whole.
#[test]
fn a_message_ends_between_rows() {
    let rows: Vec<String> = (0..40)
        .map(|n| format!("| Margin blocked for open order {n} | {n},000.00 |"))
        .collect();
    let table = format!("| Item | Value |\n|---|---|\n{}", rows.join("\n"));
    let sent = messages(&table, 200, &PLAIN);
    assert!(sent.len() > 1);
    let mut shown = Vec::new();
    for message in &sent {
        assert!(length(message) <= 200);
        let lines: Vec<&str> = message.split('\n').collect();
        assert_eq!(lines.len() % 2, 0, "a label stays with its value");
        shown.extend(lines);
    }
    for n in 0..40 {
        assert_eq!(shown[2 * n], format!("Margin blocked for open order {n}:"));
        assert_eq!(shown[2 * n + 1], format!("{n},000.00"));
    }
    let code: Vec<String> = (0..12).map(|n| format!("print({n})")).collect();
    let code = code.join("\n");
    let before = "Read the script below before you run it. ".repeat(3);
    let sent = messages(&format!("{before}\n\n```\n{code}\n```"), 160, &SLACK);
    assert_eq!(sent, [before.trim().to_string(), format!("```{code}```")]);
}

#[test]
fn a_long_answer_is_one_message_that_says_where_the_rest_is() {
    let sent = message(
        &Answer::new("Chain, 15:45 IST", &QUOTES.repeat(3)),
        700,
        &PLAIN,
    );
    assert!(length(&sent) <= 700);
    assert!(sent.starts_with("Chain, 15:45 IST\n\nThe market has closed"));
    assert!(sent.ends_with("\n\nThe rest is in the chat in OpenAlgo."));
    let short = message(&Answer::new("Funds, 15:45 IST", FUNDS), 4000, &PLAIN);
    assert_eq!(short, format!("Funds, 15:45 IST\n\n{FUNDS_PLAIN}"));
    for channel in ChannelName::ALL {
        let sent = laid_out(channel, &Answer::new("Check", &"word * ".repeat(40_000)));
        assert!(length(&sent) <= limit_of(channel).max(TELEGRAM_MAX_CHARS));
        assert!(sent.ends_with(REST_IN_OPENALGO), "{:?}", channel);
    }
}

/// No character of an answer starts a mark in Telegram, and the escapes
/// never push it past Telegram's own limit.
#[test]
fn telegram_gets_every_mark_escaped() {
    assert_eq!(
        laid_out(
            ChannelName::Telegram,
            &Answer::new("Buy_now", "a*b [x] `c`")
        ),
        "Buy\\_now\n\na\\*b \\[x] c"
    );
    let marks = laid_out(
        ChannelName::Telegram,
        &Answer::new("Check", &"a_b_c ".repeat(2_000)),
    );
    assert!(length(&marks) <= TELEGRAM_MAX_CHARS, "{}", length(&marks));
    assert!(marks.ends_with(REST_IN_OPENALGO));
}

/// Neither the account id nor a key reaches a reader by the way it is
/// written, in any of the apps; and what is no secret keeps its marks.
#[test]
fn no_app_draws_an_id_or_a_key_together_again() {
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let sends = |channel, account: &str, said: &str| {
        let answer = Answer::new(said, &format!("**SBIN** in {said}."));
        laid_out(channel, &answer.masked(|t| without_secrets(t, account)))
    };
    for channel in ChannelName::ALL {
        for (account, said) in [
            ("AB1234", "_AB1234_".to_string()),
            ("AB1234", "AB**1234**".to_string()),
            ("AB1234", "AB\\*\\*1234\\*\\*".to_string()),
            ("AB1234", "AB\u{200b}1234".to_string()),
            ("AB_1234", "AB\\_1234".to_string()),
            ("", key.replace('-', "\\-")),
        ] {
            let sent = sends(channel, account, &said);
            assert!(
                sent.matches("redacted").count() == 2,
                "{:?}: {}",
                channel,
                sent
            );
            assert!(!sent.contains("1234"), "{:?}: {}", channel, sent);
            assert!(!sent.contains("abcdef"), "{:?}: {}", channel, sent);
            assert!(sent.ends_with(REST_IN_OPENALGO), "{:?}: {}", channel, sent);
        }
    }
    let bold = |channel| sends(channel, "AB1234", "NSE");
    assert_eq!(bold(ChannelName::Slack), "NSE\n\n*SBIN* in NSE.");
    assert_eq!(bold(ChannelName::Discord), "NSE\n\n**SBIN** in NSE.");
    assert_eq!(bold(ChannelName::Telegram), "NSE\n\nSBIN in NSE.");
}

/// What is not read of a very long answer parts no word, so no key either.
#[test]
fn a_very_long_answer_is_read_up_to_a_whole_word() {
    let text = format!("{}tail-of-it", "word ".repeat(3_990));
    assert!(!Answer::new("h", &text).cut);
    let longer = format!("{}x", "abcdefg ".repeat(5_000));
    let read = Answer::new("h", &longer);
    assert!(
        read.cut && read.text.ends_with("abcdefg"),
        "{}",
        read.text.len()
    );
    assert!(read.text.len() <= READ_CHARS);
}
