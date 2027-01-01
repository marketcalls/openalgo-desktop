//! A program's text, and its words.

use super::tree::Literal;

const MARKER: &str = "]]>openui:";
const FENCE: &str = "```";

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Newline,
    Op(&'static str),
    /// A written value; a number keeps how it was written, for `.5` and the
    /// like after a name.
    Value(Literal, String),
    Name(String),
    /// `$name`.
    State(String),
    /// `@name`.
    Function(String),
}

impl Token {
    pub fn is(&self, op: &str) -> bool {
        matches!(self, Token::Op(own) if *own == op)
    }

    /// Whether a `-` after it subtracts.
    fn ends_value(&self) -> bool {
        match self {
            Token::Name(_) | Token::State(_) => true,
            Token::Value(value, _) => matches!(value, Literal::Number(_) | Literal::Text(_)),
            Token::Op(op) => matches!(*op, ")" | "]"),
            Token::Newline | Token::Function(_) => false,
        }
    }
}

/// The program text: marker lines, fences and comments removed, then trimmed.
pub fn prepare(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let text = without_fences(&content(&text));
    without_comments(&text).trim().to_string()
}

/// The content part of a stored message, or the text when it has no marker
/// lines.
fn content(text: &str) -> String {
    if !text.contains(MARKER) {
        return text.to_string();
    }
    let mut kept = Vec::new();
    let mut inside = false;
    for line in text.split('\n') {
        match line.trim().strip_prefix(MARKER) {
            Some(part) => inside = part == "content",
            None if inside => kept.push(line),
            None => {}
        }
    }
    kept.join("\n")
}

/// Whether a double-quoted string is open at the end of `line`.
fn open_string(line: &str, mut open: bool) -> bool {
    let mut escaped = false;
    for char in line.chars() {
        match char {
            _ if escaped => escaped = false,
            '\\' if open => escaped = true,
            '"' => open = !open,
            _ => {}
        }
    }
    open
}

fn is_fence(line: &str) -> bool {
    let rest = line.trim_start().strip_prefix(FENCE);
    rest.is_some_and(|rest| !rest.contains(FENCE))
}

/// Whether a line begins `name =` or `$name =`, and not `name ==`.
fn starts_statement(line: &str) -> bool {
    let line = line.trim_start();
    let line = line.strip_prefix('$').unwrap_or(line);
    let end = word_end(line);
    let Some(rest) = (end > 0).then(|| line.get(end..)).flatten() else {
        return false;
    };
    let rest = rest.trim_start().strip_prefix('=');
    rest.is_some_and(|rest| !rest.starts_with('='))
}

/// The length of the name `text` begins with, in bytes.
fn word_end(text: &str) -> usize {
    let part = |(at, char): (usize, char)| {
        let allowed = char == '_' || char.is_ascii_alphabetic() || (at > 0 && is_digit(char));
        (!allowed).then_some(at)
    };
    text.char_indices().find_map(part).unwrap_or(text.len())
}

fn is_digit(char: char) -> bool {
    char.is_ascii_digit()
}

fn first_code_line_is_statement(block: &[&str]) -> bool {
    let code = block.iter().find(|line| {
        let line = line.trim();
        !(line.is_empty() || line.starts_with("//") || line.starts_with('#'))
    });
    code.is_some_and(|line| starts_statement(line))
}

enum Fence {
    Outside,
    Code,
    /// A block of another kind of code, left out.
    Skipped,
}

/// The program out of the code fences a model wrapped it in.
fn without_fences(text: &str) -> String {
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut outside = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fence = Fence::Outside;
    let mut in_string = false;
    for line in text.split('\n') {
        match fence {
            Fence::Outside if is_fence(line) => {
                let rest = line.trim_start().get(FENCE.len()..).unwrap_or_default();
                let (tag, code) = rest.split_once(' ').unwrap_or((rest, ""));
                if tag.trim() == "openui-js" {
                    fence = Fence::Skipped;
                    continue;
                }
                current = if code.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![code]
                };
                in_string = open_string(code, false);
                fence = Fence::Code;
            }
            Fence::Outside => outside.push(line),
            Fence::Skipped if is_fence(line) => fence = Fence::Outside,
            Fence::Skipped => {}
            Fence::Code if !in_string && is_fence(line) => {
                blocks.push(std::mem::take(&mut current));
                fence = Fence::Outside;
            }
            Fence::Code => {
                current.push(line);
                in_string = open_string(line, in_string);
            }
        }
    }
    if matches!(fence, Fence::Code) {
        blocks.push(current);
    }
    let Some(first) = blocks.first() else {
        return text.to_string();
    };
    if !first_code_line_is_statement(first) && outside.iter().any(|line| starts_statement(line)) {
        return outside.join("\n");
    }
    blocks.concat().join("\n")
}

/// `text` without `//` and `#` comments, which a string may hold.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(char) = chars.next() {
        if let Some(open) = quote {
            out.push(char);
            if char == '\\' {
                out.extend(chars.next());
            } else if char == open {
                quote = None;
            }
            continue;
        }
        if char == '#' || (char == '/' && chars.peek() == Some(&'/')) {
            while chars.peek().is_some_and(|next| *next != '\n') {
                chars.next();
            }
            continue;
        }
        if matches!(char, '"' | '\'') {
            quote = Some(char);
        }
        out.push(char);
    }
    out
}

const OPERATORS: [&str; 25] = [
    "==", "!=", ">=", "<=", "&&", "||", "=", ">", "<", "+", "-", "*", "/", "%", "!", "?", ":", ".",
    ",", "(", ")", "[", "]", "{", "}",
];

/// The words of prepared program text. Never fails: an unknown character is
/// left out.
pub fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut rest = text;
    while let Some(char) = rest.chars().next() {
        let (token, used) = match char {
            '\n' => (Some(Token::Newline), 1),
            '"' | '\'' => {
                let (value, used) = read_string(rest, char);
                (
                    Some(Token::Value(Literal::Text(value.into()), String::new())),
                    used,
                )
            }
            _ if starts_number(rest, out.last()) => {
                let (token, used) = read_number(rest);
                (Some(token), used)
            }
            _ => match read_word(rest).or_else(|| read_operator(rest)) {
                Some((token, used)) => (Some(token), used),
                None => (None, char.len_utf8()),
            },
        };
        out.extend(token);
        rest = rest.get(used..).unwrap_or_default();
    }
    out
}

fn read_operator(text: &str) -> Option<(Token, usize)> {
    if let Some(op) = OPERATORS.iter().find(|op| text.starts_with(**op)) {
        return Some((Token::Op(op), op.len()));
    }
    // A single & or | reads as the doubled one.
    match text.chars().next() {
        Some('&') => Some((Token::Op("&&"), 1)),
        Some('|') => Some((Token::Op("||"), 1)),
        _ => None,
    }
}

fn starts_number(text: &str, previous: Option<&Token>) -> bool {
    let mut chars = text.chars();
    match chars.next() {
        Some('-') => chars.next().is_some_and(is_digit) && !previous.is_some_and(Token::ends_value),
        Some(char) => is_digit(char),
        None => false,
    }
}

fn digits(text: &str) -> usize {
    text.chars().take_while(|char| is_digit(*char)).count()
}

/// The number `text` begins with, and how long it is.
fn read_number(text: &str) -> (Token, usize) {
    let after = |at: usize| text.get(at..).unwrap_or_default();
    let sign = usize::from(text.starts_with('-'));
    let mut end = sign + digits(after(sign));
    if after(end).starts_with('.') {
        let decimals = digits(after(end + 1));
        if decimals > 0 {
            end += 1 + decimals;
        }
    }
    let plain = end;
    if after(end).starts_with(['e', 'E']) {
        end += 1;
        end += usize::from(after(end).starts_with(['+', '-']));
        end += digits(after(end));
    }
    let written = text.get(..end).unwrap_or_default();
    let number = written.parse::<f64>().ok();
    // A half-written power of ten, such as `1e`, is read without it.
    let number = number.or_else(|| text.get(..plain)?.parse::<f64>().ok());
    let value = Literal::Number(number.unwrap_or(0.0));
    (Token::Value(value, written.to_string()), end)
}

fn read_word(text: &str) -> Option<(Token, usize)> {
    let marked = text.strip_prefix(['$', '@']);
    let word = marked.unwrap_or(text);
    let name = word.get(..word_end(word)).filter(|name| !name.is_empty())?;
    let used = text.len() - word.len() + name.len();
    let token = match (marked.is_some(), name) {
        (true, name) if text.starts_with('$') => Token::State(name.to_string()),
        (true, name) => Token::Function(name.to_string()),
        (false, "true") => Token::Value(Literal::Flag(true), name.to_string()),
        (false, "false") => Token::Value(Literal::Flag(false), name.to_string()),
        (false, "null") => Token::Value(Literal::Null, name.to_string()),
        (false, name) => Token::Name(name.to_string()),
    };
    Some((token, used))
}

/// The string `text` begins with, and how long it is in the text. One that
/// is never closed runs to the end.
fn read_string(text: &str, quote: char) -> (String, usize) {
    let mut out = String::new();
    let mut chars = text.char_indices().skip(1);
    while let Some((at, char)) = chars.next() {
        if char == quote {
            return (out, at + 1);
        }
        if char != '\\' {
            out.push(char);
            continue;
        }
        let Some((at, escaped)) = chars.next() else {
            out.push('\\');
            break;
        };
        if quote == '"' && escaped == 'u' {
            if let Some(char) = code_point(text.get(at + 1..at + 5)) {
                out.push(char);
                chars.nth(3);
                continue;
            }
        }
        out.push(unescaped(quote, escaped));
    }
    (out, text.len())
}

/// The character of a `\uXXXX`. Half of a pair stands for no character of its
/// own, and reads as one that says so.
fn code_point(hex: Option<&str>) -> Option<char> {
    let hex = hex.filter(|hex| hex.chars().all(|char| char.is_ascii_hexdigit()))?;
    let code = u32::from_str_radix(hex, 16).ok()?;
    Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
}

fn unescaped(quote: char, char: char) -> char {
    match char {
        'n' => '\n',
        't' => '\t',
        'r' if quote == '"' => '\r',
        'b' if quote == '"' => '\u{8}',
        'f' if quote == '"' => '\u{c}',
        other => other,
    }
}
