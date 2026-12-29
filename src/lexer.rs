//! Splits source text into tokens. Whitespace and comments are not tokens;
//! they stay in the source and are copied through by position.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Lifetime,
    Literal,
    Punct,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

pub fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let mut lexer = Lexer { src, pos: 0 };
    let mut tokens = Vec::new();
    while let Some(token) = lexer.next()? {
        tokens.push(token);
    }
    Ok(tokens)
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn eat_while(&mut self, f: impl Fn(char) -> bool) {
        while let Some(c) = self.peek().filter(|c| f(*c)) {
            self.pos += c.len_utf8();
        }
    }

    fn skip_trivia(&mut self) -> Result<(), Error> {
        loop {
            self.eat_while(char::is_whitespace);
            if self.rest().starts_with("//") {
                self.eat_while(|c| c != '\n');
            } else if self.rest().starts_with("/*") {
                self.skip_block_comment()?;
            } else {
                return Ok(());
            }
        }
    }

    /// Rust block comments nest.
    fn skip_block_comment(&mut self) -> Result<(), Error> {
        let start = self.pos;
        let mut depth = 0;
        loop {
            if self.rest().starts_with("/*") {
                depth += 1;
                self.pos += 2;
            } else if self.rest().starts_with("*/") {
                depth -= 1;
                self.pos += 2;
                if depth == 0 {
                    return Ok(());
                }
            } else if let Some(c) = self.peek() {
                self.pos += c.len_utf8();
            } else {
                return Err(Error::new(start, "this comment is never closed"));
            }
        }
    }

    fn next(&mut self) -> Result<Option<Token>, Error> {
        self.skip_trivia()?;
        let start = self.pos;
        let Some(c) = self.peek() else {
            return Ok(None);
        };
        let kind = if is_ident_start(c) {
            self.ident_or_prefixed_literal()?
        } else if c.is_ascii_digit() {
            self.number();
            Kind::Literal
        } else if c == '"' {
            self.quoted('"')?;
            Kind::Literal
        } else if c == '\'' {
            self.char_or_lifetime()?
        } else {
            self.pos += c.len_utf8();
            Kind::Punct
        };
        Ok(Some(Token {
            kind,
            start,
            end: self.pos,
        }))
    }

    fn ident_or_prefixed_literal(&mut self) -> Result<Kind, Error> {
        let start = self.pos;
        self.eat_while(is_ident_continue);
        let word = &self.src[start..self.pos];
        let raw = matches!(word, "r" | "br" | "cr");
        let rest = self.rest();
        if raw && (rest.starts_with('"') || rest.starts_with('#')) {
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            if rest[hashes..].starts_with('"') {
                return self.raw_string(start, hashes);
            }
            if word == "r" && hashes == 1 {
                self.pos += 1;
                self.eat_while(is_ident_continue);
            }
        } else if matches!(word, "b" | "c") && rest.starts_with('"') {
            self.quoted('"')?;
            return Ok(Kind::Literal);
        } else if word == "b" && rest.starts_with('\'') {
            self.quoted('\'')?;
            return Ok(Kind::Literal);
        }
        Ok(Kind::Ident)
    }

    fn raw_string(&mut self, start: usize, hashes: usize) -> Result<Kind, Error> {
        self.pos += hashes + 1;
        let close = format!("\"{}", "#".repeat(hashes));
        match self.rest().find(&close) {
            Some(at) => {
                self.pos += at + close.len();
                Ok(Kind::Literal)
            }
            None => Err(Error::new(start, "this string is never closed")),
        }
    }

    fn quoted(&mut self, quote: char) -> Result<(), Error> {
        let start = self.pos;
        self.pos += 1;
        while let Some(c) = self.peek() {
            self.pos += c.len_utf8();
            if c == quote {
                return Ok(());
            }
            if c == '\\' {
                if let Some(escaped) = self.peek() {
                    self.pos += escaped.len_utf8();
                }
            }
        }
        Err(Error::new(start, "this literal is never closed"))
    }

    /// `'a'` is a character, `'a` is a lifetime.
    fn char_or_lifetime(&mut self) -> Result<Kind, Error> {
        let mut ahead = self.rest().chars().skip(1);
        let (first, second) = (ahead.next(), ahead.next());
        if first == Some('\\') || second == Some('\'') {
            self.quoted('\'')?;
            return Ok(Kind::Literal);
        }
        self.pos += 1;
        self.eat_while(is_ident_continue);
        Ok(Kind::Lifetime)
    }

    fn number(&mut self) {
        let start = self.pos;
        self.eat_while(is_ident_continue);
        let mut ahead = self.rest().chars();
        if ahead.next() == Some('.') && ahead.next().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
            self.eat_while(is_ident_continue);
        }
        let text = &self.src[start..self.pos];
        let radix = ["0x", "0b", "0o"].iter().any(|p| text.starts_with(p));
        if !radix && text.ends_with(['e', 'E']) && self.rest().starts_with(['+', '-']) {
            self.pos += 1;
            self.eat_while(is_ident_continue);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<&str> {
        let tokens = lex(src).unwrap();
        tokens.iter().map(|t| &src[t.start..t.end]).collect()
    }

    #[test]
    fn tells_characters_from_lifetimes() {
        let src = r"'a' 'a '\'' '{' 'static";
        let kinds: Vec<_> = lex(src).unwrap().iter().map(|t| t.kind).collect();
        use Kind::*;
        assert_eq!(kinds, [Literal, Lifetime, Literal, Literal, Lifetime]);
    }

    #[test]
    fn keeps_strings_whole() {
        assert_eq!(
            texts(r##"r#"a " class"# b"\"" r#type "class X {""##),
            [
                r##"r#"a " class"#"##,
                r#"b"\"""#,
                "r#type",
                r#""class X {""#
            ]
        );
    }

    #[test]
    fn splits_numbers_like_rust() {
        assert_eq!(
            texts("1..2 1.5e-3 0xE+1"),
            ["1", ".", ".", "2", "1.5e-3", "0xE", "+", "1"]
        );
    }

    #[test]
    fn skips_nested_comments() {
        assert_eq!(texts("a /* x /* y */ z */ b // c"), ["a", "b"]);
    }

    #[test]
    fn reports_an_open_string() {
        assert!(lex("let x = \"oops").is_err());
    }
}
