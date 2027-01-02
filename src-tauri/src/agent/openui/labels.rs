//! Whether a label names a figure OpenAlgo reads: a price, a candle, volume,
//! open interest or P&L.
//!
//! `render_ui` refuses a dashboard whose written numbers sit under such a
//! label. A list of words is never complete, so this only turns away the
//! labels it is sure of; the line every written number carries in the browser
//! ("Numbers typed by the assistant") is what holds for all of them.
//!
//! An ordinary label that shares a word with a market one is let through,
//! because its figures come from the web: price-to-book, an issue price,
//! consumer price inflation, a company's P&L statement.

use super::budget::{Budget, Joined, TooLarge};
use super::tree::Text;
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

/// Spellings of one term, each written as the single word the lists below
/// hold.
const SPELLINGS: [(&str, &str); 12] = [
    (
        r"\bp\s*(?:&|/|and)\s*l\b|\bpnl\b|\bprofits?\s*(?:&|/|-|and)\s*loss(?:es)?\b",
        " pnl ",
    ),
    (r"लाभ\s*(?:और|एवं|व|-|/|&)?\s*(?:हानि|नुकसान)", " pnl "),
    (r"\bmark(?:ed)?[\s-]+to[\s-]+market\b", " mtm "),
    (r"\b(?:open\s+interest)\b|ओपन\s+इंटरेस्ट", " oi "),
    (r"\bimplied\s+vol(?:atility)?\b", " iv "),
    (r"\bopen[\s,/-]*high[\s,/-]*low[\s,/-]*close\b", " ohlc "),
    (r"\b(?:put[\s/-]*call\s+ratio)\b", " pcr "),
    (r"\bmax\s+pain\b", " maxpain "),
    (
        r"\b52[\s-]*(?:weeks?|wks?|w)[\s-]+range\b",
        " yearrange high ",
    ),
    (r"\b52[\s-]*(?:weeks?|wks?|w)\b", " yearrange "),
    (r"\b(?:all|life)[\s-]*time\b", " alltime "),
    ("%", " percent "),
];

/// Terms with the word "price" or "P&L" in them that no read here brings.
const ORDINARY: &str = r"\bprices?[\s-]*(?:to|/)[\s-]*[a-z]+(?:[\s-]+value)?\b|\b(?:consumer|producer|wholesale|retail|house|home|housing|property|food|fuel|petrol|diesel|lpg|electricity|power|cement|ticket|unit|product|selling|issue|ipo|offer|buy[\s-]?back|tender|floor|reserve|support|procurement|target|strike|exercise|subscription|constant)[\s-]+prices?\b|\bprices?[\s-]+(?:index|indices|inflation|band|elasticity|targets?|hikes?|cuts?)\b|\b(?:at|in)\s+current\s+prices\b|\bpnl[\s-]+(?:statements?|accounts?|a/c)\b|\b(?:consolidated|standalone)\s+pnl\b|(?:निर्गम|उपभोक्ता|थोक|समर्थन)\s+(?:मूल्य|कीमत)";

/// Figures of a company or an economy, which come from the web.
const WEB_FIGURE: &str = r"\b(?:p/?e|p/?b|p/?s|eps|roe|roce|ebitda|revenue|sales|income|profit|margins?|dividend|debt|shareholding|holding|promoters?|market\s+cap(?:italisation)?|book\s+value)\b";

/// Words that name a market figure wherever they stand in a label.
const ALWAYS: &str = "ltp cmp price prices vwap ohlc candle candles oi pnl mtm greeks pcr maxpain gainer gainers loser losers एलटीपी भाव कीमत वॉल्यूम";

/// Words that name one only when nothing else in the label says otherwise.
const PLAIN: &str = "open high low close closing spot volume volumes iv delta gamma theta vega rho bid ask premium मूल्य उच्च निम्न बंद";
const CHANGE: &str = "change chg बदलाव परिवर्तन";

/// Words that qualify a market figure without making it something else.
const INSTRUMENTS: &str = "nifty india banknifty finnifty midcpnifty sensex bankex vix index stock share equity future futures fut option options call calls put puts ce pe atm itm otm straddle strangle शेयर";
const WHEN: &str = "day days daily today todays yesterday yesterdays prev previous last latest current live session intraday week weekly yearrange alltime 1d now आज दिन अंतिम पिछला";
const OTHER_QUALIFIERS: &str = "net total max min average avg traded position percent pct rs inr rupees lots lot contracts shares qty lakh cr";
const FILLERS: &str = "the of at in and vs s का की के और";

/// Capitals that are not a trading symbol.
const NOT_SYMBOLS: &str = "GDP CPI WPI IIP EPS IPO UPI SIP AUM NAV GST EV SUV ARPU EBITDA EBIT PAT ROE ROCE NPA NIM CASA ETF FII DII FPI FDI US UK EU FY YOY QOQ CAGR MSP R&D AI IT";

fn listed(words: &str, word: &str) -> bool {
    words.split(' ').any(|own| own == word)
}

struct Patterns {
    spellings: Vec<(Regex, &'static str)>,
    ordinary: Regex,
    web_figure: Regex,
    symbol: Regex,
}

static PATTERNS: LazyLock<Result<Patterns, regex::Error>> = LazyLock::new(|| {
    let of = |pattern: &str| Regex::new(&format!("(?i){pattern}"));
    let spelled = SPELLINGS
        .iter()
        .map(|(pattern, word)| Ok((of(pattern)?, *word)));
    Ok(Patterns {
        spellings: spelled.collect::<Result<_, regex::Error>>()?,
        ordinary: of(ORDINARY)?,
        web_figure: of(WEB_FIGURE)?,
        symbol: Regex::new("^[A-Z][A-Z0-9&-]{1,19}$")?,
    })
});

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    let splits = |char: char| char.is_whitespace() || "()[]{},;:|/+·.'’\"?!-".contains(char);
    text.split(splits).filter(|token| !token.is_empty())
}

/// Whether `label` names a company or economic figure of its own, such as
/// price-to-book, so a market word in the title above it is not about it.
pub fn names_ordinary_figure(label: &str, budget: &Budget) -> Result<bool, TooLarge> {
    let Ok(patterns) = PATTERNS.as_ref() else {
        return Ok(false);
    };
    Ok(!names_market_figure(label, budget)?
        && (patterns.ordinary.is_match(label) || patterns.web_figure.is_match(label)))
}

/// `text` with each match of `pattern` written as `word`.
fn replaced<'t>(
    text: Cow<'t, str>,
    pattern: &Regex,
    word: &str,
    budget: &Budget,
) -> Result<Cow<'t, str>, TooLarge> {
    if !pattern.is_match(&text) {
        return Ok(text);
    }
    let mut out = Joined::new(budget);
    let mut from = 0;
    for found in pattern.find_iter(&text) {
        out.push(text.get(from..found.start()).unwrap_or_default())?;
        out.push(word)?;
        from = found.end();
    }
    out.push(text.get(from..).unwrap_or_default())?;
    Ok(Cow::Owned(out.into_string()))
}

/// Whether `label` names a figure a read brings, so its numbers are never
/// written: a price, a candle or a figure worked out from them, volume, open
/// interest, a Greek or P&L.
pub fn names_market_figure(label: &str, budget: &Budget) -> Result<bool, TooLarge> {
    let Ok(patterns) = PATTERNS.as_ref() else {
        return Ok(true);
    };
    let mut text = Cow::Borrowed(label);
    for (pattern, word) in &patterns.spellings {
        text = replaced(text, pattern, word, budget)?;
    }
    let text = replaced(text, &patterns.ordinary, " \u{25a1} ", budget)?;
    // Its words are copied in small letters below, three times at most.
    budget.text(text.len() * 3)?;
    if tokens(&text).any(|token| listed(ALWAYS, &token.to_lowercase())) {
        return Ok(true);
    }
    let names_one = |part: &&str| names_one(patterns, part);
    let parts: Vec<&str> = text
        .split([',', ';', ':', '|', '·'])
        .filter(|part| !part.trim().is_empty())
        .collect();
    let every_part = parts.len() < 2 || parts.iter().all(names_one);
    let mut each = parts
        .iter()
        .filter(|part| every_part || tokens(part).count() > 1);
    Ok(each.any(names_one))
}

/// Whether every word of a label's part names a market figure or qualifies
/// one.
fn names_one(patterns: &Patterns, part: &str) -> bool {
    let (mut plain, mut changes, mut said) = (Vec::new(), false, Vec::new());
    for token in tokens(part) {
        let word = token.to_lowercase();
        if listed(PLAIN, &word) {
            plain.push(word);
        } else if listed(CHANGE, &word) {
            changes = true;
        } else if !qualifies(patterns, token, &word) {
            return false;
        } else if !listed(FILLERS, &word) {
            said.push(word);
        }
    }
    if matches!(plain.as_slice(), [only] if only == "premium" || only == "मूल्य") {
        return said.iter().any(|word| listed(INSTRUMENTS, word));
    }
    !plain.is_empty() || (changes && !said.is_empty())
}

fn qualifies(patterns: &Patterns, token: &str, word: &str) -> bool {
    let lists = [INSTRUMENTS, WHEN, OTHER_QUALIFIERS, FILLERS];
    lists.iter().any(|words| listed(words, word))
        || token.chars().all(char::is_numeric)
        || (patterns.symbol.is_match(token) && !listed(NOT_SYMBOLS, token))
}

/// Which labels of a list name a market figure.
///
/// `Open`, `High`, `Low` and `Close` are also words for tickets and risk
/// levels, so a bare one counts only when the list holds a candle's pair: an
/// open or close beside a high or low.
pub fn names_market_figures(labels: &[Text], budget: &Budget) -> Result<Vec<bool>, TooLarge> {
    budget.text(labels.iter().map(|label| label.len()).sum())?;
    let bare: Vec<String> = labels
        .iter()
        .map(|label| label.trim().to_lowercase())
        .collect();
    let holds = |words: [&str; 2]| bare.iter().any(|label| words.contains(&label.as_str()));
    let is_candle = holds(["open", "close"]) && holds(["high", "low"]);
    let is_ambiguous = |label: &str| matches!(label, "open" | "close" | "high" | "low");
    let each = labels.iter().zip(&bare);
    each.map(|(label, bare)| {
        Ok(names_market_figure(label, budget)? && (is_candle || !is_ambiguous(bare)))
    })
    .collect()
}
