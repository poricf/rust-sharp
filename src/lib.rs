//! Rust Sharp: Rust with classes and inheritance.
//!
//! [`transpile`] turns Rust Sharp source into plain Rust. Everything that is
//! not a class is copied through unchanged. [`translate`] does the same and
//! also remembers where each part came from.

mod codegen;
mod lexer;
mod parser;
mod source_map;

pub use source_map::{Location, Translation};
use std::fmt;

/// A problem in Rust Sharp source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    offset: usize,
    line: usize,
    column: usize,
    message: String,
}

impl Error {
    fn new(offset: usize, message: impl Into<String>) -> Self {
        Error {
            offset,
            line: 0,
            column: 0,
            message: message.into(),
        }
    }

    fn locate(mut self, src: &str) -> Self {
        let before = &src[..self.offset];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        self.line = before.matches('\n').count() + 1;
        self.column = before[line_start..].chars().count() + 1;
        self
    }

    /// The line, counted from 1.
    pub fn line(&self) -> usize {
        self.line
    }

    /// The column in characters, counted from 1.
    pub fn column(&self) -> usize {
        self.column
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for Error {}

/// Translate one Rust Sharp file to Rust.
pub fn transpile(src: &str) -> Result<String, Error> {
    translate(src).map(Translation::into_rust)
}

/// Translate one Rust Sharp file to Rust that can be traced back to it.
pub fn translate(src: &str) -> Result<Translation, Error> {
    lexer::lex(src)
        .and_then(|tokens| {
            let classes = parser::parse(src, &tokens)?;
            codegen::generate(src, &tokens, &classes)
        })
        .map_err(|e| e.locate(src))
}
