//! The text of a web page (the web's `page_reader._TextOf`), for a page read
//! from this computer.
//!
//! Headings, lists and tables keep their shape. **No link is kept**: a page
//! must not be able to hand the model an address to send something to. Nothing
//! of a script, a style or the head is text, and no markup is run, loaded or
//! followed. One pass over the page, whatever is wrong with its markup.

use super::providers::MAX_TITLE_CHARS;
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::LazyLock;

/// A page's words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub text: String,
    pub title: String,
}

/// Elements whose content is not text.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "canvas", "iframe", "object", "head",
];

/// Elements that stand on lines of their own.
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "main",
    "header",
    "footer",
    "nav",
    "aside",
    "ul",
    "ol",
    "table",
    "blockquote",
    "pre",
    "form",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "hr",
    "address",
    "details",
    "summary",
];

/// A tag as the markup has it. What an attribute says is never read.
enum Tag {
    Open(String),
    Close(String),
    /// `<name/>`: opened and closed at once.
    Empty(String),
    /// Nothing to read: a comment, a declaration, a tag the page ends in.
    Other,
}

#[derive(Default)]
struct Reader {
    out: String,
    title: String,
    skipping: usize,
    in_title: bool,
    in_pre: usize,
    /// The cells of the row so far.
    cells: usize,
}

fn heading(name: &str) -> Option<usize> {
    match name.as_bytes() {
        [b'h', level @ b'1'..=b'6'] => Some(usize::from(level - b'0')),
        _ => None,
    }
}

impl Reader {
    fn open(&mut self, name: &str) {
        if let Some(level) = heading(name) {
            self.out.push_str("\n\n");
            self.out.push_str(&"#".repeat(level));
            self.out.push(' ');
            return;
        }
        match name {
            // The page's own. A picture in it can have one too.
            "title" => self.in_title = self.title.is_empty(),
            // A page may leave the end of its head out.
            "body" => self.skipping = 0,
            "li" => self.out.push_str("\n- "),
            "br" => self.out.push('\n'),
            "tr" => {
                self.out.push('\n');
                self.cells = 0;
            }
            "td" | "th" => {
                if self.cells > 0 {
                    self.out.push_str(" | ");
                }
                self.cells += 1;
            }
            _ if SKIPPED.contains(&name) => self.skipping += 1,
            _ if BLOCKS.contains(&name) => {
                self.out.push_str("\n\n");
                self.in_pre += usize::from(name == "pre");
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        if name == "title" {
            self.in_title = false;
        } else if SKIPPED.contains(&name) {
            self.skipping = self.skipping.saturating_sub(1);
        } else if heading(name).is_some() || BLOCKS.contains(&name) {
            self.out.push_str("\n\n");
            self.in_pre = self.in_pre.saturating_sub(usize::from(name == "pre"));
        }
    }

    fn words(&mut self, markup: &str) {
        if self.in_title {
            self.title.push_str(&decoded(markup));
        } else if self.skipping == 0 {
            let words = decoded(markup);
            if self.in_pre > 0 {
                self.out.push_str(&words);
            } else {
                push_spaced(&mut self.out, &words);
            }
        }
    }
}

/// `words` with each run of white space as one space.
fn push_spaced(out: &mut String, words: &str) {
    let mut in_space = out.ends_with(char::is_whitespace);
    for c in words.chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if !in_space {
            out.push(' ');
        }
        in_space = c.is_whitespace();
    }
}

/// Lines trimmed, and no more than one empty one in a row.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut empty = 0;
    for line in text.lines().map(str::trim) {
        empty = if line.is_empty() { empty + 1 } else { 0 };
        if empty < 2 {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// The words of a page's markup.
pub fn words_of(markup: &str) -> Words {
    let mut reader = Reader::default();
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            reader.words(&rest[..at]);
        }
        rest = &rest[at..];
        let Some((tag, length)) = tag_at(rest) else {
            // A `<` that begins no tag is text.
            reader.words("<");
            rest = &rest[1..];
            continue;
        };
        rest = &rest[length..];
        match tag {
            Tag::Open(name) => {
                reader.open(&name);
                // What looks like a tag in there is none.
                if name == "script" || name == "style" {
                    rest = after_raw(rest, &name);
                }
            }
            Tag::Close(name) => reader.close(&name),
            Tag::Empty(name) => {
                reader.open(&name);
                reader.close(&name);
            }
            Tag::Other => {}
        }
    }
    reader.words(rest);
    let title = reader
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Words {
        text: tidy(&reader.out),
        title: title.chars().take(MAX_TITLE_CHARS).collect(),
    }
}

/// From the end tag of a script or style on; nothing when it has none.
fn after_raw<'a>(rest: &'a str, name: &str) -> &'a str {
    let closes = |at: &usize| {
        let inside = &rest.as_bytes()[at + 2..];
        inside.len() >= name.len() && inside[..name.len()].eq_ignore_ascii_case(name.as_bytes())
    };
    let end = rest.match_indices("</").map(|(at, _)| at).find(closes);
    &rest[end.unwrap_or(rest.len())..]
}

/// What the `<` at the start of `rest` begins, and its length. None when it is
/// text.
fn tag_at(rest: &str) -> Option<(Tag, usize)> {
    let to = |end: Option<usize>, after: usize| end.map_or(rest.len(), |at| at + after);
    if rest.starts_with("<!--") {
        return Some((Tag::Other, to(rest[2..].find("-->"), 5)));
    }
    if rest.starts_with("<!") || rest.starts_with("<?") {
        return Some((Tag::Other, to(rest.find('>'), 1)));
    }
    let closing = rest.starts_with("</");
    let inside = &rest[if closing { 2 } else { 1 }..];
    if !inside.starts_with(|c: char| c.is_ascii_alphabetic()) {
        // `</` with no name is a comment to a browser.
        return closing.then(|| (Tag::Other, to(rest.find('>'), 1)));
    }
    let named = inside.find(|c: char| c.is_whitespace() || c == '/' || c == '>');
    let name = inside[..named.unwrap_or(inside.len())].to_ascii_lowercase();
    let start = rest.len() - inside.len() + name.len();
    let Some(length) = tag_end(&rest[start..]) else {
        return Some((Tag::Other, rest.len()));
    };
    let end = start + length;
    let tag = if closing {
        Tag::Close(name)
    } else if rest[..end].ends_with("/>") {
        Tag::Empty(name)
    } else {
        Tag::Open(name)
    };
    Some((tag, end))
}

/// Just past the `>` of a tag, which an attribute may hold in quotes.
fn tag_end(attributes: &str) -> Option<usize> {
    let mut quote = None;
    let mut before = ' ';
    for (at, c) in attributes.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '>' => return Some(at + 1),
            None if matches!(c, '"' | '\'') && before == '=' => quote = Some(c),
            None => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    None
}

// --------------------------------------------------- characters by name

static REFERENCE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"&(#[0-9]{1,8}|#[xX][0-9a-fA-F]{1,8}|[A-Za-z][A-Za-z0-9]{1,8});").ok()
});

/// The characters HTML 4 names, each with its code point.
const NAMED: &str = "\
    quot=22 amp=26 apos=27 lt=3c gt=3e nbsp=a0 iexcl=a1 cent=a2 pound=a3 curren=a4 yen=a5 \
    brvbar=a6 sect=a7 uml=a8 copy=a9 ordf=aa laquo=ab not=ac shy=ad reg=ae macr=af deg=b0 \
    plusmn=b1 sup2=b2 sup3=b3 acute=b4 micro=b5 para=b6 middot=b7 cedil=b8 sup1=b9 ordm=ba \
    raquo=bb frac14=bc frac12=bd frac34=be iquest=bf Agrave=c0 Aacute=c1 Acirc=c2 Atilde=c3 \
    Auml=c4 Aring=c5 AElig=c6 Ccedil=c7 Egrave=c8 Eacute=c9 Ecirc=ca Euml=cb Igrave=cc \
    Iacute=cd Icirc=ce Iuml=cf ETH=d0 Ntilde=d1 Ograve=d2 Oacute=d3 Ocirc=d4 Otilde=d5 \
    Ouml=d6 times=d7 Oslash=d8 Ugrave=d9 Uacute=da Ucirc=db Uuml=dc Yacute=dd THORN=de \
    szlig=df agrave=e0 aacute=e1 acirc=e2 atilde=e3 auml=e4 aring=e5 aelig=e6 ccedil=e7 \
    egrave=e8 eacute=e9 ecirc=ea euml=eb igrave=ec iacute=ed icirc=ee iuml=ef eth=f0 \
    ntilde=f1 ograve=f2 oacute=f3 ocirc=f4 otilde=f5 ouml=f6 divide=f7 oslash=f8 ugrave=f9 \
    uacute=fa ucirc=fb uuml=fc yacute=fd thorn=fe yuml=ff OElig=152 oelig=153 Scaron=160 \
    scaron=161 Yuml=178 fnof=192 circ=2c6 tilde=2dc Alpha=391 Beta=392 Gamma=393 Delta=394 \
    Epsilon=395 Zeta=396 Eta=397 Theta=398 Iota=399 Kappa=39a Lambda=39b Mu=39c Nu=39d \
    Xi=39e Omicron=39f Pi=3a0 Rho=3a1 Sigma=3a3 Tau=3a4 Upsilon=3a5 Phi=3a6 Chi=3a7 Psi=3a8 \
    Omega=3a9 alpha=3b1 beta=3b2 gamma=3b3 delta=3b4 epsilon=3b5 zeta=3b6 eta=3b7 theta=3b8 \
    iota=3b9 kappa=3ba lambda=3bb mu=3bc nu=3bd xi=3be omicron=3bf pi=3c0 rho=3c1 \
    sigmaf=3c2 sigma=3c3 tau=3c4 upsilon=3c5 phi=3c6 chi=3c7 psi=3c8 omega=3c9 thetasym=3d1 \
    upsih=3d2 piv=3d6 ensp=2002 emsp=2003 thinsp=2009 zwnj=200c zwj=200d lrm=200e rlm=200f \
    ndash=2013 mdash=2014 lsquo=2018 rsquo=2019 sbquo=201a ldquo=201c rdquo=201d bdquo=201e \
    dagger=2020 Dagger=2021 bull=2022 hellip=2026 permil=2030 prime=2032 Prime=2033 \
    lsaquo=2039 rsaquo=203a oline=203e frasl=2044 euro=20ac image=2111 weierp=2118 \
    real=211c trade=2122 alefsym=2135 larr=2190 uarr=2191 rarr=2192 darr=2193 harr=2194 \
    crarr=21b5 lArr=21d0 uArr=21d1 rArr=21d2 dArr=21d3 hArr=21d4 forall=2200 part=2202 \
    exist=2203 empty=2205 nabla=2207 isin=2208 notin=2209 ni=220b prod=220f sum=2211 \
    minus=2212 lowast=2217 radic=221a prop=221d infin=221e ang=2220 and=2227 or=2228 \
    cap=2229 cup=222a int=222b there4=2234 sim=223c cong=2245 asymp=2248 ne=2260 equiv=2261 \
    le=2264 ge=2265 sub=2282 sup=2283 nsub=2284 sube=2286 supe=2287 oplus=2295 otimes=2297 \
    perp=22a5 sdot=22c5 lceil=2308 rceil=2309 lfloor=230a rfloor=230b lang=2329 rang=232a \
    loz=25ca spades=2660 clubs=2663 hearts=2665 diams=2666";

static BY_NAME: LazyLock<HashMap<&'static str, char>> = LazyLock::new(|| {
    let named = NAMED.split_whitespace();
    named
        .filter_map(|entry| {
            let (name, code) = entry.split_once('=')?;
            Some((name, char::from_u32(u32::from_str_radix(code, 16).ok()?)?))
        })
        .collect()
});

/// The bytes 0x80 to 0x9f of windows-1252, which pages also write as
/// character numbers.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

/// A byte of windows-1252 as a character.
pub fn windows_1252(byte: u8) -> char {
    match byte {
        0x80..=0x9f => WINDOWS_1252[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// The character `&name;` stands for, when it stands for one.
fn character(name: &str) -> Option<char> {
    let number = match name.strip_prefix('#') {
        None => return BY_NAME.get(name).copied(),
        Some(rest) => match rest.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => rest.parse(),
        },
    };
    let found = match number.ok()? {
        0 => None,
        code @ 0x80..=0x9f => Some(WINDOWS_1252[code as usize - 0x80]),
        code => char::from_u32(code),
    };
    Some(found.unwrap_or(char::REPLACEMENT_CHARACTER))
}

/// `text` with its named and numbered characters written out, in one pass: what
/// comes out is not read again. One it does not know stays as it is.
pub fn decoded(text: &str) -> String {
    let Some(reference) = REFERENCE.as_ref().filter(|_| text.contains('&')) else {
        return text.to_string();
    };
    let written = |found: &Captures<'_>| match character(&found[1]) {
        Some(c) => c.to_string(),
        None => found[0].to_string(),
    };
    reference.replace_all(text, written).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(markup: &str) -> String {
        words_of(markup).text
    }

    #[test]
    fn what_is_no_text_is_left_out() {
        for (markup, says) in [
            (
                "<p>a</p><script>if (a < b) { '<p>x</p>' }</script><p>b</p>",
                "a\n\nb",
            ),
            ("<STYLE>p>a{}</STYLE>c", "c"),
            ("<p>a<!-- <p>hidden</p> -->b</p>", "ab"),
            ("a<!-->b", "ab"),
            (
                "<noscript>Turn it on</noscript><svg><title>Logo</title></svg>c",
                "c",
            ),
            ("<a title=\"> not text\" href='>'>link</a>", "link"),
            ("a<script>never closed", "a"),
            ("a<!-- never closed", "a"),
            ("a<p class=\"never closed", "a"),
        ] {
            assert_eq!(text(markup), says, "{}", markup);
        }
        // The web's `test_a_head_left_open_does_not_hide_the_body`.
        let open = "<html><head><title>T</title><body><p>Body text survives</p></body></html>";
        assert_eq!(text(open), "Body text survives");
        let titled = "<head><title>Market\n wrap</title></head><svg><title>Logo</title></svg>x";
        assert_eq!(words_of(titled).title, "Market wrap");
    }

    /// Figures are what a page is read for: one that only looks like markup is
    /// kept, and so are the lines of a listing.
    #[test]
    fn what_only_looks_like_markup_is_text() {
        for (markup, says) in [
            ("P/E < 20 and ROE > 15", "P/E < 20 and ROE > 15"),
            ("a <3 b", "a <3 b"),
            ("&lt;b&gt; &amp;amp; &nbsp;x", "<b> &amp; x"),
            (
                "&#8377;100 &#x20b9;5 &#146;s &rupee; &#0;",
                "\u{20b9}100 \u{20b9}5 \u{2019}s &rupee; \u{fffd}",
            ),
            ("M&M; Q&A", "M&M; Q&A"),
            ("<pre>a  b\nc</pre>", "a  b\nc"),
            ("a<br>b<br/>c", "a\nb\nc"),
            ("<tr><td>1<td>2<tr><td>3<td>4", "1 | 2\n3 | 4"),
        ] {
            assert_eq!(text(markup), says, "{}", markup);
        }
    }

    /// Markup meant to be slow takes one pass like any other.
    #[test]
    fn a_page_of_broken_markup_is_read_in_one_pass() {
        let started = std::time::Instant::now();
        for piece in [
            "<", "<a ", "<!--", "</", "<script>", "&", "&#", "<a b=\"", "<title>", "<pre>",
        ] {
            words_of(&piece.repeat(3_000_000 / piece.len()));
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
    }

    #[test]
    fn every_named_character_is_one() {
        assert_eq!(BY_NAME.len(), 253);
        assert_eq!(decoded("&euro;&mdash;&hearts;"), "\u{20ac}\u{2014}\u{2665}");
        assert_eq!(windows_1252(0x93), '\u{201c}');
        assert_eq!(windows_1252(0xe9), '\u{e9}');
    }
}
