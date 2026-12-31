//! Generated Rust that remembers which source each part came from.

use std::fmt;
use std::ops::Range;

/// How a piece of output relates to its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// The same text, byte for byte.
    Copied,
    /// Stands for the source text, such as `__self_x` for `self.x`.
    Replaced,
    /// Written by us; the source is only the nearest sensible place.
    Written,
}

#[derive(Clone, Debug)]
struct Piece {
    origin: Origin,
    out: Range<usize>,
    src: Range<usize>,
}

/// Where some generated Rust came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// Bytes in the Rust Sharp source.
    pub range: Range<usize>,
    /// Whether the range is that very code, and not just the nearest place
    /// for code that Rust Sharp added.
    pub is_exact: bool,
}

/// Rust under construction. `write!` adds text that belongs to `anchor`.
#[derive(Debug, Default)]
pub struct Code {
    text: String,
    /// In order, without gaps, covering all of `text`.
    pieces: Vec<Piece>,
    anchor: Range<usize>,
}

impl fmt::Write for Code {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text);
        Ok(())
    }
}

impl Code {
    /// Set the place in the source that text from `write!` belongs to.
    pub fn set_anchor(&mut self, src: Range<usize>) {
        self.anchor = src;
    }

    /// Add text that belongs to the anchor, like `write!`.
    pub fn push_str(&mut self, text: &str) {
        self.push(Origin::Written, text, self.anchor.clone());
    }

    /// Copy a part of the source.
    pub fn copy(&mut self, src: &str, range: Range<usize>) {
        self.push(Origin::Copied, &src[range.clone()], range);
    }

    /// Write `text` where the source has `range`.
    pub fn replace(&mut self, text: &str, range: Range<usize>) {
        self.push(Origin::Replaced, text, range);
    }

    pub fn trim_end(&mut self) {
        let len = self.text.trim_end().len();
        self.text.truncate(len);
        self.pieces.retain(|p| p.out.start < len);
        if let Some(last) = self.pieces.last_mut() {
            let cut = last.out.end - len;
            last.out.end = len;
            if last.origin == Origin::Copied {
                last.src.end -= cut;
            }
        }
    }

    fn push(&mut self, origin: Origin, text: &str, src: Range<usize>) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        match self.pieces.last_mut() {
            Some(last) if origin == Origin::Written && last.origin == origin && last.src == src => {
                last.out.end = end;
            }
            _ => self.pieces.push(Piece {
                origin,
                out: start..end,
                src,
            }),
        }
    }

    pub fn finish(self) -> Translation {
        Translation {
            rust: self.text,
            pieces: self.pieces,
            classes: Vec::new(),
        }
    }
}

/// The Rust for a file, and the way back to its source.
#[derive(Clone, Debug)]
pub struct Translation {
    rust: String,
    pieces: Vec<Piece>,
    pub(crate) classes: Vec<String>,
}

impl Translation {
    /// The generated Rust.
    pub fn rust(&self) -> &str {
        &self.rust
    }

    pub fn into_rust(self) -> String {
        self.rust
    }

    /// The name of every class in the file.
    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    /// Find the source of a byte range in the generated Rust.
    pub fn locate(&self, range: Range<usize>) -> Location {
        // An empty range may touch two pieces. Text we copied says more about
        // the place than text we wrote.
        let first = self.pieces.partition_point(|p| p.out.end < range.start);
        let last = self
            .pieces
            .partition_point(|p| p.out.start < range.end.max(range.start + 1));
        let mut touched = &self.pieces[first.min(last)..last];
        if range.is_empty() {
            let known = touched.iter().position(|p| p.origin != Origin::Written);
            let at = known.unwrap_or(touched.len().saturating_sub(1));
            touched = touched.get(at..at + 1).unwrap_or_default();
        } else if touched.first().is_some_and(|p| p.out.end == range.start) {
            touched = &touched[1..];
        }
        let (Some(head), Some(tail)) = (touched.first(), touched.last()) else {
            return Location {
                range: 0..0,
                is_exact: self.rust.is_empty(),
            };
        };

        let (start, start_exact) = head.edge(range.start, false);
        let (end, end_exact) = tail.edge(range.end, !range.is_empty());
        let joined = touched.windows(2).all(|w| w[0].src.end == w[1].src.start);
        let known = touched.iter().all(|p| p.origin != Origin::Written);
        if start <= end {
            return Location {
                range: start..end,
                is_exact: start_exact && end_exact && joined && known,
            };
        }
        Location {
            range: head.src.clone(),
            is_exact: false,
        }
    }
}

impl Piece {
    /// The source position for `at`, and whether it is precise. Inside text
    /// that was not copied, that is the start or the end of the whole piece.
    fn edge(&self, at: usize, is_end: bool) -> (usize, bool) {
        match self.origin {
            Origin::Copied => (self.src.start + (at - self.out.start), true),
            Origin::Replaced if at == self.out.start => (self.src.start, true),
            Origin::Replaced if at == self.out.end => (self.src.end, true),
            _ if is_end => (self.src.end, false),
            _ => (self.src.start, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    /// `a self.x b` becomes `<a __self_x b>`.
    fn sample() -> Translation {
        let src = "a self.x b";
        let mut code = Code::default();
        code.set_anchor(0..1);
        write!(code, "<").unwrap();
        code.copy(src, 0..2);
        code.replace("__self_x", 2..8);
        code.copy(src, 8..10);
        write!(code, ">").unwrap();
        code.finish()
    }

    #[track_caller]
    fn check(out: Range<usize>, src: Range<usize>, is_exact: bool) {
        let expected = Location {
            range: src,
            is_exact,
        };
        assert_eq!(sample().locate(out), expected);
    }

    #[test]
    fn finds_copied_and_replaced_text() {
        assert_eq!(sample().rust(), "<a __self_x b>");
        check(1..2, 0..1, true);
        check(3..11, 2..8, true);
        check(1..13, 0..10, true);
    }

    #[test]
    fn a_part_of_replaced_text_is_all_of_it() {
        check(5..7, 2..8, false);
    }

    #[test]
    fn an_empty_range_prefers_real_source() {
        check(1..1, 0..0, true);
        check(11..11, 8..8, true);
        check(13..13, 10..10, true);
    }

    #[test]
    fn written_text_belongs_to_its_anchor() {
        check(0..1, 0..1, false);
        check(13..14, 0..1, false);
        check(14..14, 0..0, false);
    }

    #[test]
    fn a_range_outside_the_text_is_harmless() {
        sample().locate(99..120);
        Code::default().finish().locate(0..0);
    }
}
