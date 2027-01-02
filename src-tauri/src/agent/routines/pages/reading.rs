//! What a watched page says, kept and compared (the web's
//! `services/agent/routine_pages.py`).

use super::address;
use crate::agent::bots::memory::text::{mask, one_spaced};
use crate::agent::tools::websearch::watched::Read;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The most of a page's text that is kept and compared.
const TEXT_CHARS: usize = 20_000;
/// The most of what changed that the bot reads.
const DIFF_CHARS: usize = 4000;
const MORE: &str = "(more changed than is shown)";
/// Between two changes that do not touch.
const GAP: &str = "...";
/// The most pairs of lines that are compared one by one. Past that, all
/// between the first change and the last counts as changed; what is shown of
/// it is cut long before.
const PAIRS: usize = 1_000_000;

/// What a page said when it was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Who read it, a provider or this computer. Another one words the same
    /// page in another way.
    pub provider: String,
    pub text: String,
    pub at: DateTime<Utc>,
}

impl Kept {
    /// A page's text as it is compared: each line with its spaces folded, no
    /// empty ones, nothing that was masked in its address at `url` or looks like
    /// a key, and cut to size.
    pub fn of(read: &Read, url: &str, at: DateTime<Utc>) -> Kept {
        let lines = read.text.lines().map(one_spaced);
        let lines: Vec<String> = lines.filter(|line| !line.is_empty()).collect();
        let text = address::told(url).taken_out(&lines.join("\n"));
        Kept {
            provider: read.provider.to_string(),
            text: mask(&text).chars().take(TEXT_CHARS).collect(),
            at,
        }
    }
}

/// What a read comes to beside the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// There is none before it to compare with.
    First,
    /// The one before was read by another.
    OtherReader,
    Same,
    /// The lines that went and came.
    Changed(String),
}

pub fn compare(before: Option<&Kept>, now: &Kept) -> Found {
    match before {
        None => Found::First,
        Some(before) if before.provider != now.provider => Found::OtherReader,
        Some(before) if before.text == now.text => Found::Same,
        Some(before) => Found::Changed(cut(changes(&before.text, &now.text))),
    }
}

fn cut(text: String) -> String {
    match text.char_indices().nth(DIFF_CHARS) {
        Some((end, _)) => format!("{}\n{}", text[..end].trim_end(), MORE),
        None => text,
    }
}

/// The lines that went, with a `-`, and those that came, with a `+`, each
/// place with the line before it and after it.
fn changes(before: &str, after: &str) -> String {
    let (before, after): (Vec<&str>, Vec<&str>) =
        (before.lines().collect(), after.lines().collect());
    let lines = compared(&before, &after);
    let moved = |at: usize| lines.get(at).is_some_and(|(mark, _)| *mark != ' ');
    let (mut shown, mut last) = (Vec::new(), None);
    for (at, (mark, line)) in lines.iter().enumerate() {
        if !(moved(at) || moved(at + 1) || (at > 0 && moved(at - 1))) {
            continue;
        }
        if last.is_some_and(|last| last + 1 < at) {
            shown.push(GAP.to_string());
        }
        shown.push(format!("{}{}", mark, line));
        last = Some(at);
    }
    shown.join("\n")
}

/// Every line of both, in order: ` ` for one they share.
fn compared<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(char, &'a str)> {
    let same = |(a, b): &(&&str, &&str)| a == b;
    let head = before.iter().zip(after).take_while(same).count();
    let (old, new) = (&before[head..], &after[head..]);
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(same)
        .count();
    let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    let shared = |lines: &[&'a str]| lines.iter().map(|line| (' ', *line)).collect::<Vec<_>>();
    let mut all = shared(&before[..head]);
    all.extend(between(old, new));
    all.extend(shared(&before[before.len() - tail..]));
    all
}

/// [`compared`] of what is left between the lines both begin and end with, by
/// their longest common subsequence.
fn between<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let width = new.len() + 1;
    if old.len().saturating_mul(new.len()) > PAIRS {
        let went = old.iter().map(|line| ('-', *line));
        return went.chain(new.iter().map(|line| ('+', *line))).collect();
    }
    // `longest[i * width + j]`: how many lines `old[i..]` and `new[j..]` share.
    let mut longest = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            longest[i * width + j] = match old[i] == new[j] {
                true => longest[(i + 1) * width + j + 1] + 1,
                false => longest[(i + 1) * width + j].max(longest[i * width + j + 1]),
            };
        }
    }
    let (mut all, mut i, mut j) = (Vec::new(), 0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            all.push((' ', old[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == new.len()
            || (i < old.len() && longest[(i + 1) * width + j] >= longest[i * width + j + 1])
        {
            all.push(('-', old[i]));
            i += 1;
        } else {
            all.push(('+', new[j]));
            j += 1;
        }
    }
    all
}
