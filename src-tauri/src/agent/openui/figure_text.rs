//! Whether text drawn as a figure is a number, or holds one: `Rs 24k`,
//! `about 14`.
//!
//! A date, a time and a name with digits in it (`52-week high`, `360 ONE`,
//! `NIFTY 50`, a strike's `24000 CE`) are not. `src/lib/agent/writtenFigures.ts`
//! answers the same question in the browser, and both are held to the same
//! cases (`tests/fixtures/agent/typed_figures.json`).
//!
//! The web's patterns look behind and ahead of a match, which Rust's do not:
//! each such look is a check of its own here, on what stands beside the match.

use super::budget::{Budget, TooLarge};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

const UNIT: &str = r"%|k|m|l|b|t|bn|mn|tn|cr|crores?|lakhs?|lacs?|thousand|million|billion|trillion|bps|x|pts?|points?|lots?|shares?|contracts?|rs|inr|rupees";
const MONTH: &str = r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)";
const YEAR: &str = r"(?:199\d|20\d\d)";

struct Patterns {
    /// Dates, times and trading symbols.
    names_with_numbers: Regex,
    /// A number and the word of a name after it: `360 ONE`, `24000 CE`.
    name_after: Regex,
    unit: Regex,
    /// An index named by how many shares it holds, or an average named by
    /// its period.
    indexes_and_averages: Regex,
    after_bank: Regex,
    /// What makes an index's number a figure after all: `50.5`, `50%`.
    goes_on: Regex,
    /// Text that is a number: `24,500.50`, `Rs 24k`, `(24.5)`.
    number_first: Regex,
    /// A figure's name that starts with its period: `52-week high`.
    period_name: Regex,
    /// A figure anywhere: three digits, a decimal, grouped digits, a power
    /// of ten, a percentage or a currency.
    figure_inside: Regex,
    unit_after: Regex,
    /// What stands before a short number that is part of a name: `Leg 2`,
    /// `1 of 5`.
    numbered_name: Regex,
    /// What stands after one that names a period: `20 day average`.
    period_after: Regex,
}

/// How far before a short number the name it is part of is looked for.
const NAME_BEFORE: usize = 64;

static PATTERNS: LazyLock<Result<Patterns, regex::Error>> = LazyLock::new(patterns);

fn patterns() -> Result<Patterns, regex::Error> {
    let of = |pattern: &str| Regex::new(&format!("(?i){pattern}"));
    Ok(Patterns {
        names_with_numbers: of(&format!(
            r"{YEAR}-(?:0[1-9]|1[0-2])(?:-\d{{2}})?\b|\b\d{{1,2}}[\s-]?{MONTH}(?:[\s,'-]*(?:{YEAR}|[0-4]\d))?\b|\b{MONTH}[\s,'-]*(?:\d{{1,2}},?\s+)?{YEAR}\b|\b(?:in|since|during|year|fy|cy|q[1-4]|h[12])\s?{YEAR}\b|\b\d{{1,2}}:\d{{2}}\b|\b[a-z][a-z0-9&-]*\d{{2}}[a-z]{{3}}\d{{2}}[0-9.]*(?:ce|pe|fut)\b"
        ))?,
        name_after: Regex::new(r"\b\d[\d,.]*\s*([A-Z]{3,}|CE|PE)\b")?,
        unit: of(&format!(r"^(?:{UNIT})$"))?,
        // The longer of two numbers stands first, so a match is the whole
        // number or nothing.
        indexes_and_averages: of(
            r"(\bnifty(?:\s(?:next|midcap|smallcap|largemidcap|midsmallcap|microcap|alpha|quality))*\s(?:500|400|250|200|150|100|50))|\bbse\s(?:100|200|500|(?:150|250|400)\s(?:large|mid|small)+cap)|\bs&p\s(?:bse\s)?(?:100|200|400|500|600)|\b(?:nasdaq\s100|ftse\s(?:100|250)|nikkei\s225|kospi\s200|asx\s200|csi\s300|stoxx\s600|russell\s[123]000)|\b\d{1,3}[\s-]?(?:(?:day|week)[\s-]?)?(?:[sewd]?ma|dema|tema)s?|\b\d{1,3}[\s-](?:day|week)[\s-](?:simple\s|exponential\s|weighted\s)?(?:moving\s)?(?:average|avg)",
        )?,
        after_bank: of(r"\bbank\s$")?,
        goes_on: of(&format!(r"^(?:[^\W_]|[.,]\d|\s*(?:%|(?:{UNIT})\b))"))?,
        number_first: of(&format!(
            r"^[\s(+~<>\u{{2212}}-]*(?:(?:rs\.?|inr|usd|[\u{{20b9}}$])[\s+\u{{2212}}-]*)?\.?\d(?:(?:{UNIT})\b|[\W\d_]|$)"
        ))?,
        period_name: of(r"^(\s*\d+[\s-]?(?:day|week|wk|month|year|yr|w))[\s-]+[^\W\d_]")?,
        figure_inside: of(
            r"\d{3,}|\d[.,]\d|(?:^|[\W_])\de[+-]?\d+(?:$|[\W_])|\d\s*%|(?:\brs\.?|\binr|[\u{20b9}$])\s*\d",
        )?,
        unit_after: of(&format!(r"^\s*(?:{UNIT})(?:$|[\W_])"))?,
        numbered_name: of(
            r"(?:(?:^|[\W_])(?:account|basket|batch|bottom|bucket|cac|case|category|chapter|class|day|dax|dow|expiry|fund|group|item|leg|midcap|model|month|nifty(?:\s+next)?|no|option|part|phase|plan|portfolio|quarter|region|scenario|section|sensex|series|set|site|slot|smallcap|stage|step|stoxx|strategy|team|tier|top|type|v|version|week|year|zone)|\d\s+of)[\s.#]*$",
        )?,
        period_after: of(
            r"^[\s-]?(?:(?:day|week|wk|month|year|yr|w|bar|period)[\s-]+[^\W\d_]|(?:[sew]ma|dma|ma)(?:$|[\W\d_]))",
        )?,
    })
}

pub fn is_figure_text(text: &str, budget: &Budget) -> Result<bool, TooLarge> {
    let Ok(patterns) = PATTERNS.as_ref() else {
        // Unread, text counts as a figure: what it is drawn as is then
        // refused or labelled, never let through.
        return Ok(true);
    };
    // It is copied three times below, each time without some of its names.
    budget.text(text.len() * 3)?;
    let rest = patterns.names_with_numbers.replace_all(text, "");
    let rest = without(&patterns.name_after, &rest, |text, found| {
        let word = text.get(found.clone()).unwrap_or_default();
        let word = word.trim_start_matches(|char: char| !char.is_ascii_alphabetic());
        // Any number inside this one has the same unit after it.
        patterns.unit.is_match(word).then(|| found.end - word.len())
    });
    let rest = without(&patterns.indexes_and_averages, &rest, |text, found| {
        let (before, name) = (text.get(..found.start), text.get(found.clone()));
        let is_nifty = name.is_some_and(|name| name.to_ascii_lowercase().starts_with("nifty"));
        let is_bank = before.is_some_and(|before| patterns.after_bank.is_match(before));
        let after = text.get(found.end..).unwrap_or_default();
        let is_figure = (is_nifty && is_bank) || patterns.goes_on.is_match(after);
        // Another name may begin inside this one.
        let first = name.and_then(|name| name.chars().next());
        is_figure.then(|| found.start + first.map_or(1, char::len_utf8))
    });
    let period = patterns.period_name.captures(&rest);
    let period = period.and_then(|found| found.get(1)).map_or(0, |m| m.end());
    let rest = rest.get(period..).unwrap_or_default();
    Ok(patterns.number_first.is_match(rest)
        || patterns.figure_inside.is_match(rest)
        || holds_short_figure(patterns, rest))
}

/// `text` without the matches that are names. For one that is none, `go_on`
/// says from where to look on.
fn without(
    pattern: &Regex,
    text: &str,
    go_on: impl Fn(&str, Range<usize>) -> Option<usize>,
) -> String {
    let mut kept = String::with_capacity(text.len());
    let (mut from, mut search) = (0, 0);
    while let Some(found) = pattern.find_at(text, search) {
        if let Some(next) = go_on(text, found.range()) {
            search = next;
            continue;
        }
        kept.push_str(text.get(from..found.start()).unwrap_or_default());
        from = found.end();
        search = found.end();
    }
    kept.push_str(text.get(from..).unwrap_or_default());
    kept
}

/// Whether it holds a number of one or two digits that stands alone or with
/// its unit, and is not part of a name: `about 14`, `near 22x`.
fn holds_short_figure(patterns: &Patterns, text: &str) -> bool {
    let is_word = |char: Option<char>| char.is_some_and(char::is_alphanumeric);
    let (mut last, mut before_last) = (None, None);
    for (at, char) in text.char_indices() {
        let (before, before_that) = (last, before_last);
        (last, before_last) = (Some(char), last);
        if !char.is_numeric() || is_word(before) {
            continue;
        }
        if matches!(before, Some('-' | '+' | '/')) && is_word(before_that) {
            continue;
        }
        let (stands_before, after) = text.split_at(at);
        let digits = after.chars().take(3).take_while(|char| char.is_numeric());
        let (count, width) = digits.fold((0, 0), |(count, width), digit| {
            (count + 1, width + digit.len_utf8())
        });
        if count > 2 {
            continue;
        }
        let after = after.get(width..).unwrap_or_default();
        if patterns.unit_after.is_match(after) {
            return true;
        }
        if is_word(after.chars().next()) {
            continue;
        }
        let near = stands_before.char_indices().rev().nth(NAME_BEFORE - 1);
        let near = near.map_or(0, |(near, _)| near);
        let name = stands_before.get(near..).unwrap_or_default();
        if !(patterns.numbered_name.is_match(name) || patterns.period_after.is_match(after)) {
            return true;
        }
    }
    false
}
