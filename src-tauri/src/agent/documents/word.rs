//! A Word document: paragraphs as lines, a table row as its cells joined
//! by `|`.

use super::archive::Archive;
use super::xml::{Attributes, Reader};
use super::{Halt, Refusal, Text};

/// The part that makes a zip a Word document.
pub(super) const PART: &str = "word/document.xml";

pub(super) fn read(archive: &mut Archive<'_>, text: &mut Text) -> Result<(), Refusal> {
    archive.parse(PART, &mut Word::new(text))
}

/// Text inside `mc:Fallback` is skipped: it repeats the text box its
/// `mc:Choice` already holds. Struck text (`w:delText`) is not text.
struct Word<'t> {
    text: &'t mut Text,
    /// The paragraph being read.
    line: String,
    /// Characters held back: the line, and the row it is in.
    held: usize,
    /// Runs, text and fallbacks open now.
    runs: usize,
    in_text: bool,
    fallbacks: usize,
    /// Tables open now; only the outermost one's rows become lines.
    tables: usize,
    row: Option<Vec<String>>,
    /// What the row's finished cells take, each with its separator.
    row_length: usize,
    cell: Option<Vec<String>>,
    /// The last line written is empty, so another empty one is not.
    blank: bool,
}

impl<'t> Word<'t> {
    fn new(text: &'t mut Text) -> Self {
        Self {
            text,
            line: String::new(),
            held: 0,
            runs: 0,
            in_text: false,
            fallbacks: 0,
            tables: 0,
            row: None,
            row_length: 0,
            cell: None,
            blank: true,
        }
    }

    /// Keep `piece` until its line or row ends, or write all that is kept
    /// once it fills the text.
    fn hold(&mut self, piece: &str) -> Result<(), Halt> {
        self.line.push_str(piece);
        self.held += piece.chars().count();
        if self.held <= self.text.left {
            return Ok(());
        }
        let pending = self.pending();
        self.text.add(&pending)?;
        Err(self.text.stop())
    }

    fn pending(&self) -> String {
        let Some(cell) = &self.cell else {
            return self.line.clone();
        };
        let cell = cell
            .iter()
            .chain(Some(&self.line))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        self.row
            .iter()
            .flatten()
            .chain(Some(&cell))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn paragraph_ends(&mut self) -> Result<(), Halt> {
        let mut line = std::mem::take(&mut self.line);
        if let Some(cell) = &mut self.cell {
            if !line.is_empty() {
                cell.push(line);
                self.held += 1;
            }
            return Ok(());
        }
        self.held = 0;
        if line.is_empty() && self.blank {
            return Ok(());
        }
        self.blank = line.is_empty();
        line.push('\n');
        self.text.add(&line)
    }

    fn cell_ends(&mut self) -> Result<(), Halt> {
        let Some(cell) = self.cell.take() else {
            return Ok(());
        };
        let Some(row) = &mut self.row else {
            return Ok(());
        };
        let cell = cell.join(" ");
        self.held += 3;
        self.row_length += cell.chars().count() + 3;
        row.push(cell);
        // A row of nothing but empty cells fills the text too. Written now
        // it is cut, which ends the read.
        if self.row_length > self.text.left + 2 {
            return self.row_ends();
        }
        Ok(())
    }

    fn row_ends(&mut self) -> Result<(), Halt> {
        let Some(row) = self.row.take() else {
            return Ok(());
        };
        self.held = 0;
        self.blank = false;
        self.text.add(&(row.join(" | ") + "\n"))
    }
}

impl Reader for Word<'_> {
    fn start(&mut self, name: &str, _attributes: &Attributes<'_>) -> Result<(), Halt> {
        if name == "Fallback" {
            self.fallbacks += 1;
        }
        if self.fallbacks > 0 {
            return Ok(());
        }
        match name {
            "r" => self.runs += 1,
            "t" => self.in_text = true,
            "tab" if self.runs > 0 => return self.hold("\t"),
            "br" | "cr" if self.runs > 0 => return self.hold("\n"),
            "tbl" => self.tables += 1,
            "tr" if self.tables == 1 => (self.row, self.row_length) = (Some(Vec::new()), 0),
            "tc" if self.tables == 1 => self.cell = Some(Vec::new()),
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), Halt> {
        if self.in_text && self.fallbacks == 0 {
            return self.hold(text);
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), Halt> {
        if self.fallbacks > 0 {
            if name == "Fallback" {
                self.fallbacks -= 1;
            }
            return Ok(());
        }
        match name {
            "r" => self.runs -= 1,
            "t" => self.in_text = false,
            "p" => return self.paragraph_ends(),
            "tc" if self.tables == 1 => return self.cell_ends(),
            "tr" if self.tables == 1 => return self.row_ends(),
            "tbl" => self.tables -= 1,
            _ => {}
        }
        Ok(())
    }
}
