//! Shows what rustc says about the generated Rust as messages about the
//! Rust Sharp source it came from.

use crate::json::Json;
use rust_sharp::{Location, Translation};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::ops::Range;

pub struct Report<'a> {
    /// The source file, as the user named it.
    file: &'a str,
    src: &'a str,
    translation: &'a Translation,
    /// The generated file that rustc was given.
    generated: &'a str,
    color: bool,
    /// The byte in the generated Rust where each message was first seen.
    seen: HashMap<String, usize>,
    codes: BTreeSet<String>,
    errors: usize,
    /// rustc found a syntax error, and may stumble over what follows from it.
    broken_syntax: bool,
    /// An error was about code that is not in the source.
    hidden: bool,
}

/// A part of the source with something to say about it.
struct Mark {
    range: Range<usize>,
    label: String,
    is_primary: bool,
}

const RED: &str = "1;31";
const YELLOW: &str = "1;33";
const BLUE: &str = "1;34";
const CYAN: &str = "1;36";
const GREEN: &str = "32";
const BOLD: &str = "1";

impl<'a> Report<'a> {
    pub fn new(
        file: &'a str,
        src: &'a str,
        translation: &'a Translation,
        generated: &'a str,
        color: bool,
    ) -> Self {
        Report {
            file,
            src,
            translation,
            generated,
            color,
            seen: HashMap::new(),
            codes: BTreeSet::new(),
            errors: 0,
            broken_syntax: false,
            hidden: false,
        }
    }

    /// What to show for one line that rustc wrote to stderr.
    pub fn line(&mut self, line: &str) -> String {
        let Some(json) = Json::parse(line) else {
            return format!("{line}\n");
        };
        match json.get("message").str() {
            Some(message) => self.diagnostic(&json, message).unwrap_or_default(),
            None => String::new(),
        }
    }

    /// The last words when rustc has failed.
    pub fn summary(&self) -> String {
        let count = match self.errors {
            0 => String::new(),
            1 => " because of 1 error".to_string(),
            n => format!(" because of {n} errors"),
        };
        let mut out = format!(
            "{}{}",
            self.paint(RED, "error"),
            self.paint(BOLD, &format!(": could not compile {}{count}", self.file))
        );
        if let Some(code) = self.codes.first() {
            let _ = write!(out, "\nTo learn more, try `rustc --explain {code}`.");
        }
        if self.hidden {
            let _ = write!(
                out,
                "\nSome of this is about code that Rust Sharp added; see it with `rsharp emit {}`.",
                self.file
            );
        }
        out
    }

    /// `None` for a message that adds nothing.
    fn diagnostic(&mut self, json: &Json, message: &str) -> Option<String> {
        let level = json.get("level").str().unwrap_or("error");
        let spans = json.get("spans").items();
        let is_count = message.starts_with("aborting due to") || message.ends_with(" emitted");
        if level == "failure-note" || (spans.is_empty() && is_count) {
            return None;
        }
        let code = json.get("code").get("code").str();
        let mut message = self.clean(message);
        let mut marks = self.marks(spans);

        let primary = spans.iter().find(|s| s.get("is_primary").is_true());
        let place = primary.and_then(|s| self.place(s));
        let unset = place
            .as_ref()
            .filter(|(_, at)| code == Some("E0381") && !at.is_exact)
            .and_then(|_| unset_field(&message));
        let is_error = level.starts_with("error");
        let is_added = unset.is_none() && place.as_ref().is_some_and(|(_, at)| !at.is_exact);
        if is_error && is_added && self.broken_syntax {
            return None;
        }
        self.hidden |= is_error && is_added;
        self.broken_syntax |= is_error && code.is_none() && place.is_some();
        if let Some((field, always)) = &unset {
            let path = if *always { "" } else { " on every path" };
            message = format!("this constructor does not set field `{field}`{path}");
            for mark in &mut marks {
                mark.label = match mark.is_primary {
                    true => format!("`self.{field}` must have a value when this ends"),
                    false => mark.label.replace("binding", "field"),
                };
            }
        }

        // Every class compiles its own copy of an inherited method, so one
        // mistake there comes back once per class.
        if let Some((start, at)) = place {
            let mut key = format!("{level} {:?} {code:?}", at.range);
            if code.is_none() || !at.is_exact {
                key.push_str(&message);
            }
            if *self.seen.entry(key).or_insert(start) != start {
                return None;
            }
        }
        self.errors += usize::from(is_error);
        if let Some(code) = code.filter(|c| is_error && c.starts_with('E')) {
            self.codes.insert(code.to_string());
        }

        let color = if is_error { RED } else { YELLOW };
        let title = match code.filter(|c| c.starts_with('E')) {
            Some(code) => format!("{level}[{code}]"),
            None => level.to_string(),
        };
        let mut out = format!(
            "{}{}\n",
            self.paint(color, &title),
            self.paint(BOLD, &format!(": {message}"))
        );
        let width = self.gutter(&marks);
        self.snippet(&mut out, &marks, width, color);
        self.foreign(&mut out, spans, width);
        let mut after_code = !marks.is_empty();
        for child in json.get("children").items() {
            let text = self.child(child, width);
            if after_code && !text.is_empty() {
                self.row(&mut out, None, width, "");
            }
            if !text.is_empty() {
                after_code = !child.get("spans").items().is_empty();
            }
            out.push_str(&text);
        }
        out.push('\n');
        Some(out)
    }

    /// A note or help message under a diagnostic.
    fn child(&self, json: &Json, width: usize) -> String {
        let mut out = String::new();
        let level = json.get("level").str().unwrap_or("note");
        let message = self.clean(json.get("message").str().unwrap_or_default());
        let spans = json.get("spans").items();
        let color = if level == "help" { CYAN } else { BOLD };
        let title = self.paint(color, level);
        if spans.is_empty() {
            let indent = format!("\n{}", " ".repeat(width + level.len() + 5));
            let message = message.replace('\n', &indent);
            let bar = self.paint(BLUE, "=");
            let _ = writeln!(out, "{} {bar} {title}: {message}", " ".repeat(width));
            return out;
        }
        let is_suggestion = |s: &Json| s.get("suggested_replacement").str().is_some();
        if spans.iter().any(is_suggestion) {
            // A change to code that is not in the source is no help.
            if let Some(lines) = self.suggestion(spans) {
                let _ = writeln!(out, "{title}: {message}");
                self.show_changes(&mut out, &lines, width);
            }
            return out;
        }
        let _ = writeln!(out, "{title}: {message}");
        let marks = self.marks(spans);
        self.snippet(&mut out, &marks, width.max(self.gutter(&marks)), color);
        self.foreign(&mut out, spans, width);
        out
    }

    // ---- places -------------------------------------------------------

    /// Where a span is: its first byte in the generated Rust, and its source.
    fn place(&self, span: &Json) -> Option<(usize, Location)> {
        // Code from a macro of another file belongs to where it was called.
        let mut span = span;
        while span.get("file_name").str() != Some(self.generated) {
            span = span.get("expansion").get("span");
            if *span == Json::Null {
                return None;
            }
        }
        let start = span.get("byte_start").index()?;
        let end = span.get("byte_end").index()?;
        let at = self.translation.locate(start..end);
        self.src.get(at.range.clone())?;
        Some((start, at))
    }

    fn marks(&self, spans: &[Json]) -> Vec<Mark> {
        let mut marks: Vec<Mark> = Vec::new();
        for span in spans {
            let Some((_, at)) = self.place(span) else {
                continue;
            };
            let mark = Mark {
                range: at.range,
                label: self.clean(span.get("label").str().unwrap_or_default()),
                is_primary: span.get("is_primary").is_true(),
            };
            let same = |m: &Mark| m.range == mark.range && m.label == mark.label;
            if !marks.iter().any(same) {
                marks.push(mark);
            }
        }
        marks
    }

    /// Point at files that are not ours, such as the standard library.
    fn foreign(&self, out: &mut String, spans: &[Json], width: usize) {
        for span in spans.iter().filter(|s| self.place(s).is_none()) {
            let file = span.get("file_name").str().unwrap_or_default();
            let line = span.get("line_start").index().unwrap_or_default();
            let column = span.get("column_start").index().unwrap_or_default();
            let arrow = self.paint(BLUE, "-->");
            let _ = writeln!(out, "{}{arrow} {file}:{line}:{column}", " ".repeat(width));
        }
    }

    /// The line of a byte, counted from 0.
    fn line_of(&self, offset: usize) -> usize {
        self.src[..offset].matches('\n').count()
    }

    fn line_start(&self, offset: usize) -> usize {
        self.src[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        let rest = &self.src[offset..];
        let end = offset + rest.find('\n').unwrap_or(rest.len());
        if self.src[offset..end].ends_with('\r') {
            end - 1
        } else {
            end
        }
    }

    // ---- drawing ------------------------------------------------------

    fn paint(&self, color: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{color}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    /// The width of the largest line number.
    fn gutter(&self, marks: &[Mark]) -> usize {
        let last = marks.iter().map(|m| self.line_of(m.range.end) + 1).max();
        last.unwrap_or(1).to_string().len()
    }

    fn row(&self, out: &mut String, number: Option<usize>, width: usize, text: &str) {
        let number = number.map_or(String::new(), |n| (n + 1).to_string());
        let bar = self.paint(BLUE, &format!("{number:width$} |"));
        let space = if text.is_empty() { "" } else { " " };
        let _ = writeln!(out, "{bar}{space}{text}");
    }

    fn snippet(&self, out: &mut String, marks: &[Mark], width: usize, color: &str) {
        let Some(main) = marks.iter().find(|m| m.is_primary).or(marks.first()) else {
            return;
        };
        let at = main.range.start;
        let column = self.src[self.line_start(at)..at].chars().count() + 1;
        let _ = writeln!(
            out,
            "{}{} {}:{}:{column}",
            " ".repeat(width),
            self.paint(BLUE, "-->"),
            self.file,
            self.line_of(at) + 1
        );
        self.row(out, None, width, "");

        let mut lines: BTreeMap<usize, Vec<Mark>> = BTreeMap::new();
        for mark in marks {
            for part in self.split(mark) {
                let line = self.line_of(part.range.start);
                lines.entry(line).or_default().push(part);
            }
        }
        let mut previous = None;
        for (line, mut marks) in lines {
            match previous.map(|p| line - p) {
                Some(2) => {
                    let text = self.src.lines().nth(line - 1).unwrap_or_default();
                    self.row(out, Some(line - 1), width, &shown(text));
                }
                Some(3..) => {
                    let _ = writeln!(out, "{}", self.paint(BLUE, "..."));
                }
                _ => {}
            }
            previous = Some(line);
            let start = self.line_start(marks[0].range.start);
            let text = &self.src[start..self.line_end(marks[0].range.start)];
            self.row(out, Some(line), width, &shown(text));
            // One row for each, so that labels never run into each other.
            marks.sort_by_key(|m| std::cmp::Reverse((m.range.start, m.is_primary)));
            for mark in marks {
                let before = width_of(&self.src[start..mark.range.start]);
                let len = width_of(&self.src[mark.range.clone()]).max(1);
                let (symbol, color) = if mark.is_primary {
                    ("^", color)
                } else {
                    ("-", BLUE)
                };
                let indent = format!("\n{}", " ".repeat(width + before + len + 4));
                let label = mark.label.replace('\n', &indent);
                let text = format!("{} {label}", symbol.repeat(len));
                let text = self.paint(color, text.trim_end());
                self.row(out, None, width, &format!("{}{text}", " ".repeat(before)));
            }
        }
    }

    /// A mark over several lines becomes one on the first line and one, with
    /// the label, on the last.
    fn split(&self, mark: &Mark) -> Vec<Mark> {
        let Range { start, end } = mark.range;
        let part = |range, label: &str| Mark {
            range,
            label: label.to_string(),
            is_primary: mark.is_primary,
        };
        let first_end = self.line_end(start);
        if end <= first_end {
            return vec![part(start..end, &mark.label)];
        }
        let last_start = self.line_start(end);
        let last = &self.src[last_start..end];
        let last_start = last_start + last.len() - last.trim_start().len();
        if last_start == end {
            return vec![part(start..first_end.max(start), &mark.label)];
        }
        vec![
            part(start..first_end.max(start), ""),
            part(last_start..end, &mark.label),
        ]
    }

    // ---- suggestions --------------------------------------------------

    /// The source lines that a suggestion changes, as (line, new text), for
    /// each alternative. `None` if it changes more than the source has.
    fn suggestion(&self, spans: &[Json]) -> Option<Vec<(usize, String)>> {
        let mut edits = Vec::new();
        for span in spans {
            let (_, at) = self.place(span)?;
            let new = self.clean(span.get("suggested_replacement").str()?);
            if !at.is_exact {
                return None;
            }
            edits.push((at.range, new));
        }
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let overlap = |w: &[(Range<usize>, String)]| {
            w[0].0.end > w[1].0.start || w[0].0.start == w[1].0.start
        };
        // Two texts for one place are alternatives, not one change.
        let groups: Vec<_> = if edits.windows(2).any(overlap) {
            edits.chunks(1).take(4).collect()
        } else {
            vec![&edits[..]]
        };
        let mut lines = Vec::new();
        for edits in groups {
            let mut rest = edits;
            while let Some((first, _)) = rest.first() {
                let line_start = self.line_start(first.start);
                let mut copied = line_start;
                let mut text = String::new();
                while let Some((range, new)) = rest.first() {
                    if range.start > self.line_end(copied) {
                        break;
                    }
                    text.push_str(&self.src[copied..range.start]);
                    text.push_str(new);
                    copied = range.end;
                    rest = &rest[1..];
                }
                text.push_str(&self.src[copied..self.line_end(copied)]);
                lines.push((self.line_of(line_start), text));
            }
        }
        Some(lines)
    }

    fn show_changes(&self, out: &mut String, lines: &[(usize, String)], width: usize) {
        let last = lines.iter().map(|(line, _)| line + 1).max().unwrap_or(1);
        let width = width.max(last.to_string().len());
        self.row(out, None, width, "");
        for (line, text) in lines {
            for (i, text) in text.trim_end().lines().enumerate() {
                let number = self.paint(BLUE, &format!("{:<width$}", line + i + 1));
                let _ = writeln!(
                    out,
                    "{number} {}",
                    self.paint(GREEN, &format!("+ {}", shown(text)))
                );
            }
        }
    }

    // ---- wording ------------------------------------------------------

    /// Replace the names that Rust Sharp makes up with what they stand for.
    fn clean(&self, text: &str) -> String {
        let mut text = text.replace(self.generated, self.file);
        if text.contains("__") {
            for class in self.translation.classes() {
                text = text.replace(&format!("self.__base_{class}_"), "base.");
                text = text.replace(&format!("__base_{class}_"), "");
            }
            text = text.replace("__self_", "self.").replace("__new", "new");
        }
        for class in self.translation.classes() {
            for (from, to) in [
                (format!("dyn {class}Class"), format!("dyn {class}")),
                (format!("struct `{class}`"), format!("class `{class}`")),
                (format!("enum `{class}`"), format!("class `{class}`")),
            ] {
                text = replace_word(&text, &from, &to);
            }
        }
        text
    }
}

/// The field in rustc's message about using `self.x` before it is set, and
/// whether it is never set at all.
fn unset_field(message: &str) -> Option<(String, bool)> {
    let (_, rest) = message.split_once("`self.")?;
    let (field, _) = rest.split_once('`')?;
    Some((field.to_string(), !message.contains("possibly")))
}

/// Replace `from` where no longer name continues it.
fn replace_word(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let (before, found) = rest.split_at(at);
        let after = &found[from.len()..];
        let continues = after.starts_with(|c: char| c == '_' || c.is_alphanumeric());
        out.push_str(before);
        out.push_str(if continues { from } else { to });
        rest = after;
    }
    out + rest
}

/// Source as it is printed: a tab has no fixed width.
fn shown(text: &str) -> String {
    text.replace('\t', "    ")
}

/// The columns that `text` takes in a terminal. East Asian characters and
/// emoji take two.
fn width_of(text: &str) -> usize {
    let width = |c| match c {
        '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{A4CF}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE6F}'
        | '\u{FF00}'..='\u{FF60}'
        | '\u{1F300}'..='\u{1FAFF}'
        | '\u{20000}'..='\u{3FFFD}' => 2,
        _ => 1,
    };
    shown(text).chars().map(width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
class A {
    x: u8;
    new() { }
    fn f(&self) { \"🦀\"; nope }
}
class B : A {}
";

    /// Report a message about the `nth` place where the Rust has `text`.
    fn message(rust: &str, text: &str, nth: usize) -> String {
        let (start, _) = rust.match_indices(text).nth(nth).unwrap();
        let end = start + text.len();
        format!(
            r#"{{"message":"bad `{text}`","code":{{"code":"E0001"}},"level":"error","spans":[
            {{"file_name":"gen.rs","byte_start":{start},"byte_end":{end},"is_primary":true,"label":"here"}}],
            "children":[{{"message":"one\ntwo","level":"note","spans":[]}},
            {{"message":"try","level":"help","spans":[{{"file_name":"gen.rs","byte_start":{start},
            "byte_end":{end},"suggested_replacement":"yes"}}]}}]}}"#
        )
        .replace('\n', " ")
    }

    #[test]
    fn draws_the_source_and_drops_repeats() {
        let translation = rust_sharp::translate(SRC).unwrap();
        let rust = translation.rust();
        let mut report = Report::new("a.rsharp", SRC, &translation, "gen.rs", false);
        let expected = "\
error[E0001]: bad `nope`
 --> a.rsharp:4:24
  |
4 |     fn f(&self) { \"🦀\"; nope }
  |                         ^^^^ here
  |
  = note: one
          two
help: try
  |
4 +     fn f(&self) { \"🦀\"; yes }

";
        assert_eq!(report.line(&message(rust, "nope", 0)), expected);
        // The copy that `B` inherits.
        assert_eq!(report.line(&message(rust, "nope", 1)), "");
        assert_eq!(
            report.summary(),
            "error: could not compile a.rsharp because of 1 error\n\
             To learn more, try `rustc --explain E0001`."
        );
    }

    #[test]
    fn says_when_the_code_is_not_in_the_source() {
        let translation = rust_sharp::translate(SRC).unwrap();
        let mut report = Report::new("a.rsharp", SRC, &translation, "gen.rs", false);
        let shown = report.line(&message(translation.rust(), "Self {", 0));
        assert!(shown.contains("a.rsharp:3:5"), "{shown}");
        assert!(!shown.contains("help"), "{shown}");
        assert!(report.summary().contains("rsharp emit a.rsharp"));
    }

    #[test]
    fn passes_on_what_is_not_json() {
        let translation = rust_sharp::translate(SRC).unwrap();
        let mut report = Report::new("a.rsharp", SRC, &translation, "gen.rs", false);
        assert_eq!(report.line("a crash"), "a crash\n");
    }

    #[test]
    fn translates_names_back() {
        let src = "class Dog {}\nclass DogHouse {}\n";
        let translation = rust_sharp::translate(src).unwrap();
        let report = Report::new("a.rsharp", src, &translation, "gen.rs", false);
        for (from, to) in [
            ("`dyn DogClass`", "`dyn Dog`"),
            ("`dyn DogHouseClass`", "`dyn DogHouse`"),
            ("`dyn DogClassic`", "`dyn DogClassic`"),
            ("struct `Dog`", "class `Dog`"),
            ("`__self_name`", "`self.name`"),
            ("self.__base_Dog_speak()", "base.speak()"),
            ("a file gen.rs", "a file a.rsharp"),
        ] {
            assert_eq!(report.clean(from), to);
        }
    }
}
