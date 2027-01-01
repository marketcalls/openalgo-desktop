//! The Agent's markdown as a chat app shows it on a phone (the web's
//! `services/agent/chat_markdown.py`).
//!
//! No chat app draws a table. Where the app has a monospace block, a table
//! whose padded rows fit one line of a phone becomes an aligned one: its
//! header, a rule, then the rows, number columns to the right. Every other
//! table is laid out as lines: `Label: value` for one of two columns, and a
//! block for each row of a wider one, its first cell as the title.
//!
//! What the layout puts in bold or in monospace holds plain words, since no
//! app draws anything nested inside either. A message of [`messages`] ends
//! between two rows of a table and never inside an aligned one or a code
//! block, unless one alone is longer than a message.

use super::inline::{inline, Markup, PLAIN};
use unicode_width::UnicodeWidthStr;

/// About what a 360 px wide phone shows on one line of a chat at the default
/// text size.
const PHONE_LINE_CHARS: usize = 32;

/// Header words that say nothing about a two-column table's values.
const PLAIN_HEADERS: [&str; 15] = [
    "",
    "attribute",
    "description",
    "detail",
    "details",
    "field",
    "item",
    "key",
    "metric",
    "name",
    "parameter",
    "particulars",
    "property",
    "value",
    "values",
];

/// Shown for an empty value in a two-column table, so its label is not lost.
const NO_VALUE: &str = "-";

/// A markdown table's cells as written, every row as wide as the header.
#[derive(Debug, PartialEq, Eq)]
struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    Line(&'a str),
    Table(Table),
    /// The lines of a fenced block, between its fences.
    Code(Vec<&'a str>),
}

/// A cell as shown, and as plain words, which is what a phone's line counts.
struct Words {
    shown: String,
    plain: String,
}

pub fn length(text: &str) -> usize {
    text.chars().count()
}

/// The characters `lines` add to a message, a line break after each.
fn size(lines: &[String]) -> usize {
    lines.iter().map(|line| length(line) + 1).sum()
}

/// More than any text has, and with room to count past it.
const ALL_OF_IT: usize = usize::MAX / 2;

/// All of `text` in plain words.
pub fn plain(text: &str) -> String {
    messages(text, ALL_OF_IT, &PLAIN).join("\n")
}

/// `text` in `markup`, as messages of at most `limit` characters.
pub fn messages(text: &str, limit: usize, markup: &Markup) -> Vec<String> {
    let mut out = Vec::new();
    let (mut lines, mut so_far): (Vec<String>, usize) = Default::default();
    for part in parts(text) {
        for group in groups(&part, markup, limit) {
            let more = size(&group);
            if !lines.is_empty() && so_far + more > limit + 1 {
                out.extend(pieces(&std::mem::take(&mut lines).join("\n"), limit));
                so_far = 0;
            }
            so_far += more;
            lines.extend(group);
        }
    }
    out.extend(pieces(&lines.join("\n"), limit));
    out
}

/// `text` cut into messages of at most `limit` characters, at a line break
/// where there is one in the second half of a message.
fn pieces(text: &str, limit: usize) -> Vec<String> {
    let limit = limit.max(1);
    let mut rest = text.trim();
    let mut out = Vec::new();
    while length(rest) > limit {
        let full = rest
            .char_indices()
            .nth(limit)
            .map_or(rest.len(), |(at, _)| at);
        let at_break = rest[..full]
            .rfind('\n')
            .filter(|at| length(&rest[..*at]) > limit / 2);
        let (head, tail) = rest.split_at(at_break.unwrap_or(full));
        out.push(head.trim_end().to_string());
        rest = tail.trim_start_matches('\n');
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// The run of backticks or tildes that opens or closes a code block.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let text = line.trim_start_matches(' ');
    let sign = text.chars().next().filter(|c| "`~".contains(*c))?;
    let run = text.chars().take_while(|c| *c == sign).count();
    (line.len() - text.len() <= 3 && run >= 3).then_some((sign, run))
}

/// `text` as its lines, each code block and each table gathered into one
/// part.
fn parts(text: &str) -> Vec<Part<'_>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let (part, spans) = part_at(&lines[at..]);
        found.push(part);
        at += spans;
    }
    found
}

/// The part that starts `lines`, and how many of them it spans.
fn part_at<'a>(lines: &[&'a str]) -> (Part<'a>, usize) {
    if let Some((sign, run)) = fence_of(lines[0]) {
        let closes = |line: &&str| {
            let line = line.trim();
            length(line) >= run && line.chars().all(|c| c == sign)
        };
        // Never closed, it runs to the end.
        let end = lines[1..].iter().position(closes);
        let inside = end.unwrap_or(lines.len() - 1);
        let spans = (inside + 2).min(lines.len());
        return (Part::Code(lines[1..=inside].to_vec()), spans);
    }
    match table_at(lines) {
        Some(table) => {
            let spans = table.rows.len() + 2;
            (Part::Table(table), spans)
        }
        None => (Part::Line(lines[0]), 1),
    }
}

/// `line` at each of its pipes that no backslash stands before.
fn at_pipes(line: &str) -> Vec<&str> {
    let mut cells = Vec::new();
    let (mut from, mut before) = (0, ' ');
    for (at, c) in line.char_indices() {
        if c == '|' && before != '\\' {
            cells.push(&line[from..at]);
            from = at + 1;
        }
        before = c;
    }
    cells.push(&line[from..]);
    cells
}

fn has_pipe(line: &str) -> bool {
    at_pipes(line).len() > 1
}

fn cells(line: &str) -> Vec<String> {
    let body = line.trim();
    let body = body.strip_prefix('|').unwrap_or(body);
    let body = match body.strip_suffix('|') {
        Some(inner) if !inner.ends_with('\\') => inner,
        _ => body,
    };
    at_pipes(body)
        .into_iter()
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// `:---`, `---:` and the like.
fn is_rule(cell: &str) -> bool {
    let dashes = cell.strip_prefix(':').unwrap_or(cell);
    let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
    !dashes.is_empty() && dashes.chars().all(|c| c == '-')
}

/// The table whose header is the first of `lines`, if there is one. A header
/// and its rule with no row under them are left as written.
fn table_at(lines: &[&str]) -> Option<Table> {
    let (first, rule) = (lines.first()?, lines.get(1)?);
    if !has_pipe(first) || !has_pipe(rule) {
        return None;
    }
    let (header, rule) = (cells(first), cells(rule));
    if rule.len() != header.len() || !rule.iter().all(|cell| is_rule(cell)) {
        return None;
    }
    let rows: Vec<Vec<String>> = lines[2..]
        .iter()
        .take_while(|line| has_pipe(line))
        .map(|line| row(line, header.len()))
        .collect();
    (!rows.is_empty()).then_some(Table { header, rows })
}

/// A row as wide as its header: short rows end in empty cells, and cells
/// past the last column stay in it, so a value holding a stray pipe is never
/// dropped.
fn row(line: &str, columns: usize) -> Vec<String> {
    let mut found = cells(line);
    if found.len() > columns {
        let last = found.split_off(columns - 1).join(" | ");
        found.push(last);
    }
    found.resize(columns, String::new());
    found
}

/// The lines `part` becomes, in groups a message never ends inside.
fn groups(part: &Part<'_>, markup: &Markup, limit: usize) -> Vec<Vec<String>> {
    match part {
        Part::Line(line) => vec![vec![text_line(line, markup)]],
        Part::Code(lines) => {
            let lines = lines.iter().map(|line| line.to_string()).collect();
            vec![monospace(lines, markup)]
        }
        Part::Table(table) => table_groups(table, markup, limit),
    }
}

/// `lines` in a monospace block where the app has one.
fn monospace(mut lines: Vec<String>, markup: &Markup) -> Vec<String> {
    let fence = markup.fence;
    if fence.is_empty() || lines.is_empty() {
        return lines;
    }
    if markup.fence_alone {
        lines.insert(0, fence.to_string());
        lines.push(fence.to_string());
        return lines;
    }
    lines[0].insert_str(0, fence);
    if let Some(last) = lines.last_mut() {
        last.push_str(fence);
    }
    lines
}

/// The words of a heading line.
fn heading_of(line: &str) -> Option<&str> {
    let text = line.trim_start_matches(' ');
    let signs = text.chars().take_while(|c| *c == '#').count();
    let rest = &text[signs..];
    if line.len() - text.len() > 3 || !(1..=6).contains(&signs) || !rest.starts_with([' ', '\t']) {
        return None;
    }
    let said = rest.trim();
    // A closing run of signs stands apart from the words.
    let bare = said.trim_end_matches('#');
    Some(if bare.is_empty() || bare.ends_with([' ', '\t']) {
        bare.trim_end()
    } else {
        said
    })
}

fn text_line(line: &str, markup: &Markup) -> String {
    match heading_of(line) {
        Some(heading) => markup.bold(&inline(heading, &PLAIN)),
        None => inline(line, markup),
    }
}

/// A cell in `markup` on one line; its line breaks become semicolons.
fn cell_words(cell: &str, markup: &Markup) -> String {
    let broken = ["<br>", "<br/>", "<br />", "<BR>", "<BR/>", "<BR />"]
        .iter()
        .fold(cell.to_string(), |cell, tag| cell.replace(tag, "\n"));
    let lines: Vec<String> = broken
        .split('\n')
        .map(|line| {
            let shown = inline(line, markup);
            shown.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("; ")
}

fn words(cell: &str, markup: &Markup) -> Words {
    Words {
        shown: cell_words(cell, markup),
        plain: cell_words(cell, &PLAIN),
    }
}

fn bold_words(cell: &str, markup: &Markup) -> Words {
    let plain = cell_words(cell, &PLAIN);
    Words {
        shown: markup.bold(&plain),
        plain,
    }
}

fn table_groups(table: &Table, markup: &Markup, limit: usize) -> Vec<Vec<String>> {
    if let Some(lines) = aligned(table).filter(|_| !markup.fence.is_empty()) {
        let fenced = monospace(lines, markup);
        if size(&fenced) <= limit {
            return vec![fenced];
        }
    }
    if table.header.len() > 2 {
        return wide_groups(table, markup);
    }
    let rows = table.rows.iter().map(|row| match row.as_slice() {
        [label, value] => pair(&words(label, markup), &value_words(value, markup)),
        _ => row.iter().map(|cell| cell_words(cell, markup)).collect(),
    });
    let mut groups: Vec<Vec<String>> = rows
        .filter(|group: &Vec<String>| group.iter().any(|line| !line.is_empty()))
        .collect();
    if let (Some(heading), Some(first)) = (table_heading(&table.header), groups.first_mut()) {
        first.insert(0, markup.bold(&heading));
    }
    groups
}

/// What a table of one or two columns says above its rows: each header that
/// is not a plain word such as "Item" or "Value".
fn table_heading(header: &[String]) -> Option<String> {
    let said: Vec<String> = header
        .iter()
        .map(|cell| cell_words(cell, &PLAIN))
        .filter(|word| !PLAIN_HEADERS.contains(&word.to_lowercase().as_str()))
        .collect();
    (!said.is_empty()).then(|| said.join(": "))
}

/// A two-column table's value in bold; a dash when it is empty.
fn value_words(cell: &str, markup: &Markup) -> Words {
    let value = bold_words(cell, markup);
    if value.plain.is_empty() {
        return Words {
            shown: NO_VALUE.into(),
            plain: NO_VALUE.into(),
        };
    }
    value
}

/// One block per row: its first cell as the title, then a line for each
/// other cell with a value.
fn wide_groups(table: &Table, markup: &Markup) -> Vec<Vec<String>> {
    let headers: Vec<Words> = table.header[1..]
        .iter()
        .map(|cell| words(cell, markup))
        .collect();
    let mut groups: Vec<Vec<String>> = Vec::new();
    for row in &table.rows {
        let title = bold_words(&row[0], markup);
        let mut block = Vec::new();
        if !title.plain.is_empty() {
            block.push(title.shown);
        }
        for (header, cell) in headers.iter().zip(&row[1..]) {
            let value = words(cell, markup);
            if !value.plain.is_empty() {
                block.extend(pair(header, &value));
            }
        }
        if block.is_empty() {
            continue;
        }
        if !groups.is_empty() {
            block.insert(0, String::new());
        }
        groups.push(block);
    }
    groups
}

/// `Label: value` on one line, or the label above its value when both are
/// too wide for one line of a phone. A row with neither is no lines.
fn pair(label: &Words, value: &Words) -> Vec<String> {
    if label.plain.is_empty() {
        let says = !value.plain.is_empty() && value.plain != NO_VALUE;
        return says.then(|| value.shown.clone()).into_iter().collect();
    }
    if length(&label.plain) + 2 + length(&value.plain) <= PHONE_LINE_CHARS {
        return vec![format!("{}: {}", label.shown, value.shown)];
    }
    vec![format!("{}:", label.shown), value.shown.clone()]
}

/// Digits with commas, a sign, a decimal point, a percent, a currency sign,
/// brackets and spaces.
fn is_number(cell: &str) -> bool {
    cell.chars().any(|c| c.is_ascii_digit())
        && cell.chars().all(|c| {
            c.is_ascii_digit() || c.is_whitespace() || ",.%()+-\u{2212}\u{20b9}$".contains(c)
        })
}

/// The table as aligned rows under its header and a rule; none when a padded
/// row is wider than one line of a phone, or a cell holds a backtick that
/// would end the block.
fn aligned(table: &Table) -> Option<Vec<String>> {
    let plain = |row: &Vec<String>| -> Vec<String> {
        row.iter().map(|cell| cell_words(cell, &PLAIN)).collect()
    };
    let header = plain(&table.header);
    let rows: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(plain)
        .filter(|row| row.iter().any(|cell| !cell.is_empty()))
        .collect();
    let mut all = rows.iter().chain([&header]).flatten();
    if rows.is_empty() || all.any(|cell| cell.contains('`')) {
        return None;
    }
    let column = |at: usize| rows.iter().map(move |row| row[at].as_str());
    let columns: Vec<(usize, bool)> = header
        .iter()
        .enumerate()
        .map(|(at, head)| {
            let widest = column(at).map(UnicodeWidthStr::width).max();
            let numbers = column(at).any(|cell| !cell.is_empty())
                && column(at).all(|cell| cell.is_empty() || is_number(cell));
            (widest.unwrap_or(0).max(head.width()), numbers)
        })
        .collect();
    let wide: usize = columns.iter().map(|(width, _)| width + 1).sum();
    if wide > PHONE_LINE_CHARS + 1 {
        return None;
    }
    let rule: Vec<String> = columns
        .iter()
        .map(|(width, _)| "-".repeat(*width))
        .collect();
    let mut lines = vec![padded(&header, &columns), rule.join(" ")];
    lines.extend(rows.iter().map(|row| padded(row, &columns)));
    Some(lines)
}

/// One aligned row: a number column's cells to the right, the others to the
/// left.
fn padded(row: &[String], columns: &[(usize, bool)]) -> String {
    let cells: Vec<String> = row
        .iter()
        .zip(columns)
        .map(|(cell, (width, number))| {
            let gap = " ".repeat(width.saturating_sub(cell.width()));
            if *number {
                format!("{}{}", gap, cell)
            } else {
                format!("{}{}", cell, gap)
            }
        })
        .collect();
    cells.join(" ").trim_end().to_string()
}
