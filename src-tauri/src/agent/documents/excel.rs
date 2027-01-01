//! An Excel workbook: each sheet's rows as CSV lines, under its name.

use super::archive::Archive;
use super::xml::{attribute, Attributes, Reader};
use super::{printable, Halt, Refusal, Text};
use crate::services::symbol_service::csv_field;
use chrono::{Datelike, NaiveDate, NaiveTime, TimeDelta};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

/// The part that makes a zip an Excel workbook.
pub(super) const PART: &str = "xl/workbook.xml";
const RELATIONS: &str = "xl/_rels/workbook.xml.rels";
const SHARED_STRINGS: &str = "xl/sharedStrings.xml";
const STYLES: &str = "xl/styles.xml";

/// Excel's own limits: columns (XFD is the last), cell styles, characters of
/// a number format, and more formats than the about 250 it keeps.
const MOST_COLUMNS: usize = 16_384;
const MOST_STYLES: usize = 64_000;
const MOST_FORMAT_CHARS: usize = 255;
const MOST_FORMATS: usize = 1_000;
/// Sheets and relations a workbook may name.
const MOST_SHEETS: usize = 2_000;

/// What of a number format says nothing about dates: colours and conditions,
/// quoted text, escaped and padding characters.
static FORMAT_NOISE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"\[[^\]]*\]|"[^"]*"|\\.|_."#).ok());

pub(super) fn read(archive: &mut Archive<'_>, text: &mut Text) -> Result<(), Refusal> {
    let mut workbook = Workbook::default();
    archive.parse(PART, &mut workbook)?;
    let mut relations = Relations::default();
    if archive.has(RELATIONS) {
        archive.parse(RELATIONS, &mut relations)?;
    }
    let mut strings = SharedStrings::new(text.left, archive.limits().shared_strings);
    if archive.has(SHARED_STRINGS) {
        archive.parse(SHARED_STRINGS, &mut strings)?;
    }
    let mut styles = Styles::default();
    if archive.has(STYLES) {
        archive.parse(STYLES, &mut styles)?;
    }
    let mut first = true;
    for sheet in &workbook.sheets {
        let Some(part) = relations
            .targets
            .get(&sheet.relation)
            .and_then(|target| part_name(target))
            .filter(|part| archive.has(part))
        else {
            continue;
        };
        let gap = if first { "" } else { "\n" };
        let heading = format!("{}Sheet: {}\n", gap, printable(&sheet.name));
        if text.add(&heading).is_err() {
            return Ok(());
        }
        first = false;
        archive.parse(
            &part,
            &mut Sheet {
                text: &mut *text,
                strings: &strings,
                styles: &styles,
                day_zero: workbook.day_zero(),
                row: BTreeMap::new(),
                held: 0,
                next_column: 0,
                cell: Cell::default(),
                in_value: false,
            },
        )?;
        if text.truncated {
            return Ok(());
        }
    }
    Ok(())
}

/// The part a relation's target names, as the archive spells it. Only ever
/// looked up in the archive.
fn part_name(target: &str) -> Option<String> {
    if let Some(from_root) = target.strip_prefix('/') {
        return Some(from_root.trim_start_matches('/').to_string());
    }
    let mut steps = vec!["xl"];
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                steps.pop()?;
            }
            name => steps.push(name),
        }
    }
    Some(steps.join("/"))
}

struct Named {
    name: String,
    /// The relation that leads to its part.
    relation: String,
}

/// The sheets in their order, and which day the workbook counts from.
#[derive(Default)]
struct Workbook {
    sheets: Vec<Named>,
    from_1904: bool,
}

impl Workbook {
    fn day_zero(&self) -> NaiveDate {
        let day = match self.from_1904 {
            true => NaiveDate::from_ymd_opt(1904, 1, 1),
            false => NaiveDate::from_ymd_opt(1899, 12, 30),
        };
        day.unwrap_or_default()
    }
}

impl Reader for Workbook {
    fn start(&mut self, name: &str, attributes: &Attributes<'_>) -> Result<(), Halt> {
        let named = |key| attribute(attributes, key).unwrap_or_default().to_string();
        if name == "sheet" && self.sheets.len() < MOST_SHEETS {
            self.sheets.push(Named {
                name: named("name"),
                relation: named("id"),
            });
        } else if name == "workbookPr" {
            self.from_1904 = matches!(named("date1904").to_lowercase().as_str(), "1" | "true");
        }
        Ok(())
    }
}

/// Which part each relation leads to.
#[derive(Default)]
struct Relations {
    targets: HashMap<String, String>,
}

impl Reader for Relations {
    fn start(&mut self, name: &str, attributes: &Attributes<'_>) -> Result<(), Halt> {
        if name != "Relationship" || self.targets.len() >= MOST_SHEETS {
            return Ok(());
        }
        if let Some(id) = attribute(attributes, "Id") {
            let target = attribute(attributes, "Target").unwrap_or_default();
            self.targets.insert(id.to_string(), target.to_string());
        }
        Ok(())
    }
}

/// What a cell style shows a number as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shows {
    date: bool,
    time: bool,
}

impl Shows {
    /// A format Excel knows by its number, or one the workbook adds.
    fn of(format: i64, added: &HashMap<i64, Shows>) -> Self {
        let (date, time) = match format {
            14..=17 => (true, false),
            18..=21 | 45..=47 => (false, true),
            22 => (true, true),
            _ => return added.get(&format).copied().unwrap_or_default(),
        };
        Self { date, time }
    }

    fn of_code(code: &str) -> Self {
        let code: String = code.chars().take(MOST_FORMAT_CHARS).collect();
        let code = match FORMAT_NOISE.as_ref() {
            Some(noise) => noise.replace_all(&code, "").to_lowercase(),
            None => code.to_lowercase(),
        };
        Self {
            date: code.contains(['d', 'y']),
            time: code.contains(['h', 's']),
        }
    }
}

/// Which cell styles show a date, a time or both.
#[derive(Default)]
struct Styles {
    added: HashMap<i64, Shows>,
    cells: Vec<Shows>,
    in_cells: bool,
}

impl Styles {
    fn shows(&self, style: Option<&str>) -> Shows {
        usize::try_from(number(style))
            .ok()
            .and_then(|style| self.cells.get(style))
            .copied()
            .unwrap_or_default()
    }
}

impl Reader for Styles {
    fn start(&mut self, name: &str, attributes: &Attributes<'_>) -> Result<(), Halt> {
        let format = || number(attribute(attributes, "numFmtId"));
        match name {
            "numFmt" if self.added.len() < MOST_FORMATS => {
                let code = attribute(attributes, "formatCode").unwrap_or_default();
                self.added.insert(format(), Shows::of_code(code));
            }
            "cellXfs" => self.in_cells = true,
            "xf" if self.in_cells && self.cells.len() < MOST_STYLES => {
                self.cells.push(Shows::of(format(), &self.added));
            }
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), Halt> {
        match name {
            "cellXfs" => Err(Halt::Enough),
            _ => Ok(()),
        }
    }
}

/// The strings cells name by number.
struct SharedStrings {
    strings: Vec<String>,
    /// Every string of the workbook was kept.
    complete: bool,
    most: usize,
    /// Characters kept of one string, and what it still takes.
    longest: usize,
    left: usize,
    current: Option<String>,
    in_text: bool,
    /// How a word is read aloud (`rPh`) is not part of it.
    phonetic: usize,
}

impl SharedStrings {
    fn new(longest: usize, most: usize) -> Self {
        Self {
            strings: Vec::new(),
            complete: true,
            most,
            longest,
            left: longest,
            current: None,
            in_text: false,
            phonetic: 0,
        }
    }
}

impl Reader for SharedStrings {
    fn start(&mut self, name: &str, _attributes: &Attributes<'_>) -> Result<(), Halt> {
        match name {
            "si" if self.strings.len() >= self.most => {
                self.complete = false;
                return Err(Halt::Enough);
            }
            "si" => (self.current, self.left) = (Some(String::new()), self.longest),
            "rPh" => self.phonetic += 1,
            "t" if self.phonetic == 0 => self.in_text = true,
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), Halt> {
        if self.in_text {
            if let Some(current) = &mut self.current {
                append(current, &mut self.left, text);
            }
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), Halt> {
        match name {
            "t" => self.in_text = false,
            "rPh" => self.phonetic -= 1,
            "si" => self.strings.extend(self.current.take()),
            _ => {}
        }
        Ok(())
    }
}

/// Add as much of `piece` as `left` characters hold.
fn append(to: &mut String, left: &mut usize, piece: &str) {
    for c in piece.chars().take(*left) {
        to.push(c);
        *left -= 1;
    }
}

/// The cell being read.
#[derive(Default)]
struct Cell {
    /// Where it stands (`r`), what its value is (`t`) and its style (`s`).
    place: Option<String>,
    holds: Option<String>,
    style: Option<String>,
    value: String,
    left: usize,
}

/// One worksheet's rows. An empty cell holds nothing in memory.
struct Sheet<'s> {
    text: &'s mut Text,
    strings: &'s SharedStrings,
    styles: &'s Styles,
    day_zero: NaiveDate,
    row: BTreeMap<usize, String>,
    /// Characters the row holds so far.
    held: usize,
    next_column: usize,
    cell: Cell,
    in_value: bool,
}

impl Sheet<'_> {
    fn cell_ends(&mut self) -> Result<(), Halt> {
        let cell = std::mem::take(&mut self.cell);
        let column = column(cell.place.as_deref()).unwrap_or(self.next_column);
        self.next_column = column + 1;
        if column >= MOST_COLUMNS {
            return Ok(());
        }
        let shown = self.shown(cell)?;
        if shown.is_empty() {
            return Ok(());
        }
        self.held += shown.chars().count() + 1;
        self.row.insert(column, shown);
        if self.held > self.text.left {
            let line = self.line();
            self.text.add(&line)?;
            return Err(self.text.stop());
        }
        Ok(())
    }

    /// The row as one CSV line, its gaps as empty cells.
    fn line(&self) -> String {
        let mut line = String::new();
        let mut at = 0;
        for (column, shown) in &self.row {
            line.extend(std::iter::repeat_n(',', column - at));
            line.push_str(&csv_field(shown));
            at = *column;
        }
        line.push('\n');
        line
    }

    fn shown(&mut self, cell: Cell) -> Result<String, Halt> {
        match cell.holds.as_deref().unwrap_or("n") {
            "s" => self.shared(&cell.value),
            "b" if cell.value == "1" => Ok("TRUE".into()),
            "b" => Ok("FALSE".into()),
            "n" if !cell.value.is_empty() => {
                let shows = self.styles.shows(cell.style.as_deref());
                Ok(moment(&cell.value, self.day_zero, shows).unwrap_or(cell.value))
            }
            _ => Ok(cell.value),
        }
    }

    fn shared(&mut self, value: &str) -> Result<String, Halt> {
        let index = value.trim().parse::<usize>().ok();
        match index.and_then(|index| self.strings.strings.get(index)) {
            Some(string) => Ok(string.clone()),
            None if self.strings.complete => Ok(String::new()),
            None => Err(self.text.stop()),
        }
    }
}

impl Reader for Sheet<'_> {
    fn start(&mut self, name: &str, attributes: &Attributes<'_>) -> Result<(), Halt> {
        match name {
            "row" => {
                self.row.clear();
                (self.held, self.next_column) = (0, 0);
            }
            "c" => {
                let named = |key| attribute(attributes, key).map(str::to_string);
                self.cell = Cell {
                    place: named("r"),
                    holds: named("t"),
                    style: named("s"),
                    value: String::new(),
                    // One more than fits, so that a longer value is cut.
                    left: self.text.left + 1,
                };
            }
            "v" | "t" => self.in_value = true,
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), Halt> {
        if self.in_value {
            append(&mut self.cell.value, &mut self.cell.left, text);
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), Halt> {
        match name {
            "v" | "t" => self.in_value = false,
            "c" => return self.cell_ends(),
            "row" if !self.row.is_empty() => {
                let line = self.line();
                return self.text.add(&line);
            }
            _ => {}
        }
        Ok(())
    }
}

/// `B` of `B12` as 1; none when the place is not spelled like one.
fn column(place: Option<&str>) -> Option<usize> {
    let place = place?;
    let letters = place.bytes().take_while(u8::is_ascii_uppercase).count();
    let (letters, row) = place.split_at(letters);
    if !(1..=3).contains(&letters.len()) || !row.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let number = letters
        .bytes()
        .fold(0, |sum, letter| sum * 26 + usize::from(letter - b'A') + 1);
    Some(number - 1)
}

/// A style or format number; the first one where it is not a number.
fn number(value: Option<&str>) -> i64 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// The date, the time or both that a number of days stands for.
fn moment(days: &str, day_zero: NaiveDate, shows: Shows) -> Option<String> {
    let format = match (shows.date, shows.time) {
        (true, true) => "%Y-%m-%d %H:%M:%S",
        (true, false) => "%Y-%m-%d",
        (false, true) => "%H:%M:%S",
        (false, false) => return None,
    };
    let seconds = (days.trim().parse::<f64>().ok()? * 86_400.0).round_ties_even();
    // Past the year 9999 either way.
    if seconds.is_nan() || seconds.abs() > 4e11 {
        return None;
    }
    let after = TimeDelta::try_seconds(seconds as i64)?;
    let at = day_zero
        .and_time(NaiveTime::MIN)
        .checked_add_signed(after)?;
    (1..=9999)
        .contains(&at.year())
        .then(|| at.format(format).to_string())
}
