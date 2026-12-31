//! Finds the classes in a file. Types, expressions and bodies are kept as
//! token ranges: rustc parses those, not us.

use crate::lexer::{Kind, Token};
use crate::Error;
use std::ops::Range;

/// A range of token indices.
pub type Span = Range<usize>;

/// A range of bytes in the source.
pub type Bytes = Range<usize>;

pub struct Class {
    pub name: String,
    pub offset: usize,
    pub vis: String,
    pub is_abstract: bool,
    pub base: Option<Base>,
    pub fields: Vec<Field>,
    pub ctor: Option<Ctor>,
    pub methods: Vec<Method>,
    pub consts: Vec<Const>,
    /// The whole class, from its visibility to its closing brace.
    pub span: Span,
}

pub struct Base {
    pub name: String,
    pub offset: usize,
}

pub struct Field {
    /// The comments and attributes in front.
    pub lead: Bytes,
    pub vis: String,
    pub name: String,
    pub offset: usize,
    pub ty: Span,
    pub default: Option<Span>,
}

pub struct Ctor {
    pub lead: Bytes,
    pub vis: String,
    pub offset: usize,
    pub params: Vec<Param>,
    pub base_args: Option<Span>,
    pub body: Span,
}

pub struct Param {
    /// `None` when the parameter is a pattern such as `(a, b)`.
    pub name: Option<String>,
    pub offset: usize,
    /// The pattern, without a leading `mut`.
    pub pattern: Bytes,
    pub is_mut: bool,
    pub ty: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    Plain,
    Virtual,
    Override,
    Abstract,
}

pub struct Method {
    pub lead: Bytes,
    pub cfgs: Vec<Span>,
    pub vis: String,
    pub dispatch: Dispatch,
    /// `async`, `const`, `unsafe`, as written.
    pub qualifiers: String,
    pub name: String,
    pub offset: usize,
    /// `&self`, `&mut self`, ... or `None` for a static method.
    pub receiver: Option<String>,
    pub params: Vec<Param>,
    pub ret: Option<Span>,
    pub is_generic: bool,
    /// Everything between the name and the body.
    pub signature: Span,
    pub body: Option<Span>,
}

pub struct Const {
    pub lead: Bytes,
    pub name: String,
    pub span: Span,
}

pub fn parse(src: &str, tokens: &[Token]) -> Result<Vec<Class>, Error> {
    let mut p = Parser {
        src,
        tokens,
        pos: 0,
    };
    let mut classes = Vec::new();
    let mut depth = 0usize;
    while p.pos < tokens.len() {
        if p.at_class() {
            if depth > 0 {
                return Err(p.error("a class must be at the top level of the file"));
            }
            classes.push(p.class()?);
            continue;
        }
        match p.text(p.pos) {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => depth = depth.saturating_sub(1),
            _ => {}
        }
        p.pos += 1;
    }
    Ok(classes)
}

struct Parser<'a> {
    src: &'a str,
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn text(&self, i: usize) -> &'a str {
        self.tokens.get(i).map_or("", |t| &self.src[t.start..t.end])
    }

    fn is_ident(&self, i: usize) -> bool {
        self.tokens.get(i).is_some_and(|t| t.kind == Kind::Ident)
    }

    fn offset(&self) -> usize {
        self.tokens
            .get(self.pos)
            .map_or(self.src.len(), |t| t.start)
    }

    fn error(&self, message: impl Into<String>) -> Error {
        Error::new(self.offset(), message)
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.text(self.pos) == text;
        self.pos += usize::from(found);
        found
    }

    fn expect(&mut self, text: &str) -> Result<(), Error> {
        if self.eat(text) {
            return Ok(());
        }
        let found = match self.text(self.pos) {
            "" => "the end of the file".to_string(),
            t => format!("`{t}`"),
        };
        Err(self.error(format!("expected `{text}`, found {found}")))
    }

    fn ident(&mut self, what: &str) -> Result<String, Error> {
        if !self.is_ident(self.pos) {
            return Err(self.error(format!("expected {what}")));
        }
        self.pos += 1;
        Ok(self.text(self.pos - 1).to_string())
    }

    /// The index after an optional `pub` or `pub(...)` at `i`.
    fn after_vis(&self, i: usize) -> usize {
        if self.text(i) != "pub" {
            return i;
        }
        let scoped = self.text(i + 1) == "("
            && matches!(self.text(i + 2), "crate" | "super" | "self" | "in");
        if !scoped {
            return i + 1;
        }
        let close = (i + 2..self.tokens.len()).find(|j| self.text(*j) == ")");
        close.map_or(i + 1, |j| j + 1)
    }

    fn vis(&mut self) -> String {
        let end = self.after_vis(self.pos);
        let text = self.slice(self.pos..end);
        self.pos = end;
        text.to_string()
    }

    fn slice(&self, span: Span) -> &'a str {
        if span.is_empty() {
            return "";
        }
        &self.src[self.tokens[span.start].start..self.tokens[span.end - 1].end]
    }

    /// `class` is only a keyword where Rust allows no identifier pair.
    fn at_class(&self) -> bool {
        let mut i = self.after_vis(self.pos);
        if self.text(i) == "abstract" {
            i += 1;
        }
        self.text(i) == "class"
            && self.is_ident(i + 1)
            && matches!(self.text(i + 2), "{" | ":" | "<")
    }

    fn class(&mut self) -> Result<Class, Error> {
        let start = self.pos;
        let vis = self.vis();
        let is_abstract = self.eat("abstract");
        self.expect("class")?;
        let offset = self.offset();
        let name = self.ident("a class name")?;
        if self.text(self.pos) == "<" {
            return Err(self.error("generic classes are not supported yet"));
        }
        let base =
            if self.eat(":") {
                let offset = self.offset();
                let name = self.ident("a base class")?;
                match self.text(self.pos) {
                    "," | "+" => return Err(self.error(
                        "a class has one base class; implement traits with `impl Trait for Class`",
                    )),
                    "<" => return Err(self.error("generic classes are not supported yet")),
                    _ => Some(Base { name, offset }),
                }
            } else {
                None
            };
        self.expect("{")?;
        let mut class = Class {
            name,
            offset,
            vis,
            is_abstract,
            base,
            fields: Vec::new(),
            ctor: None,
            methods: Vec::new(),
            consts: Vec::new(),
            span: start..start,
        };
        while !self.eat("}") {
            if self.pos >= self.tokens.len() {
                return Err(Error::new(class.offset, "this class is never closed"));
            }
            self.member(&mut class)?;
        }
        class.span = start..self.pos;
        Ok(class)
    }

    fn member(&mut self, class: &mut Class) -> Result<(), Error> {
        let lead_start = self.tokens[self.pos - 1].end;
        let mut cfgs = Vec::new();
        while self.text(self.pos) == "#" {
            let start = self.pos;
            self.pos += 1;
            let is_cfg = self.text(self.pos + 1) == "cfg";
            self.group()?;
            if is_cfg {
                cfgs.push(start..self.pos);
            }
        }
        let lead = &self.src[lead_start..self.offset()];
        let lead_start = lead_start + lead.len() - lead.trim_start().len();
        let lead = lead_start..lead_start + lead.trim().len();
        let start = self.pos;
        let vis = self.vis();

        if self.text(self.pos) == "new" && self.text(self.pos + 1) == "(" {
            if class.ctor.is_some() {
                return Err(self.error("a class has one constructor; use a static `fn` for others"));
            }
            class.ctor = Some(self.ctor(lead, vis)?);
        } else if self.text(self.pos) == "const" && self.text(self.pos + 2) == ":" {
            self.pos += 1;
            let name = self.ident("a constant name")?;
            self.until(&[";"], false)?;
            self.expect(";")?;
            let span = start..self.pos;
            class.consts.push(Const { lead, name, span });
        } else if self.is_ident(self.pos) && self.text(self.pos + 1) == ":" {
            class.fields.push(self.field(lead, vis)?);
        } else {
            class.methods.push(self.method(lead, cfgs, vis)?);
        }
        Ok(())
    }

    fn field(&mut self, lead: Bytes, vis: String) -> Result<Field, Error> {
        let offset = self.offset();
        let name = self.ident("a field name")?;
        self.expect(":")?;
        let ty = self.ty(&["=", ";", ","])?;
        if self.text(self.pos) == "," {
            return Err(self.error("fields in a class end with `;`"));
        }
        let default = if self.eat("=") {
            Some(self.until(&[";"], false)?)
        } else {
            None
        };
        self.expect(";")?;
        Ok(Field {
            lead,
            vis,
            name,
            offset,
            ty,
            default,
        })
    }

    fn ctor(&mut self, lead: Bytes, vis: String) -> Result<Ctor, Error> {
        let offset = self.offset();
        self.expect("new")?;
        let (receiver, params) = self.params()?;
        if receiver.is_some() {
            return Err(Error::new(offset, "a constructor does not take `self`"));
        }
        if let Some(p) = params.iter().find(|p| p.name.is_none()) {
            return Err(Error::new(p.offset, "a constructor parameter needs a name"));
        }
        let base_args = if self.eat(":") {
            self.expect("base")?;
            let group = self.group()?;
            Some(group.start + 1..group.end - 1)
        } else {
            None
        };
        if self.text(self.pos) != "{" {
            self.expect("{")?;
        }
        let body = self.group()?;
        Ok(Ctor {
            lead,
            vis,
            offset,
            params,
            base_args,
            body,
        })
    }

    fn method(&mut self, lead: Bytes, cfgs: Vec<Span>, vis: String) -> Result<Method, Error> {
        let mut dispatch = Dispatch::Plain;
        let mut qualifiers = String::new();
        while !self.eat("fn") {
            let next = match self.text(self.pos) {
                "virtual" => Dispatch::Virtual,
                "override" => Dispatch::Override,
                "abstract" => Dispatch::Abstract,
                q @ ("async" | "const" | "unsafe") => {
                    qualifiers.push_str(q);
                    qualifiers.push(' ');
                    self.pos += 1;
                    continue;
                }
                _ => return Err(self.error("expected a field, a constructor or a method")),
            };
            if dispatch != Dispatch::Plain {
                return Err(self.error("use only one of `virtual`, `override` and `abstract`"));
            }
            dispatch = next;
            self.pos += 1;
        }
        let offset = self.offset();
        let name = self.ident("a method name")?;
        let sig_start = self.pos;
        let mut is_generic = self.text(self.pos) == "<";
        if is_generic {
            self.until(&["("], true)?;
        }
        let (receiver, params) = self.params()?;
        if receiver.is_none() && dispatch != Dispatch::Plain {
            return Err(Error::new(
                offset,
                "a method without `self` cannot be overridden",
            ));
        }
        let ret = if self.text(self.pos) == "-" && self.text(self.pos + 1) == ">" {
            self.pos += 2;
            Some(self.ty(&["{", ";", "where"])?)
        } else {
            None
        };
        if self.text(self.pos) == "where" {
            is_generic = true;
            self.until(&["{", ";"], true)?;
        }
        let signature = sig_start..self.pos;
        let body = if self.text(self.pos) == "{" {
            Some(self.group()?)
        } else {
            self.expect(";")?;
            None
        };
        match (dispatch, &body) {
            (Dispatch::Abstract, Some(_)) => {
                return Err(Error::new(offset, "an abstract method has no body"))
            }
            (Dispatch::Abstract, None) | (_, Some(_)) => {}
            (_, None) => return Err(Error::new(offset, "this method needs a body")),
        }
        Ok(Method {
            lead,
            cfgs,
            vis,
            dispatch,
            qualifiers,
            name,
            offset,
            receiver,
            params,
            ret,
            is_generic,
            signature,
            body,
        })
    }

    fn params(&mut self) -> Result<(Option<String>, Vec<Param>), Error> {
        if self.text(self.pos) != "(" {
            self.expect("(")?;
        }
        let end = self.pos + self.group_len()?;
        self.pos += 1;
        let mut receiver = None;
        let mut params = Vec::new();
        while self.pos < end - 1 {
            let offset = self.offset();
            let pattern = self.until(&[":", ",", ")"], false)?;
            let is_self = pattern.clone().any(|i| self.text(i) == "self");
            if self.text(self.pos) != ":" {
                if !is_self || receiver.is_some() || !params.is_empty() {
                    return Err(Error::new(offset, "this parameter needs a type"));
                }
                let words: Vec<_> = pattern.map(|i| self.text(i)).collect();
                receiver = Some(words.join(" ").replace("& ", "&"));
            } else {
                self.pos += 1;
                let ty = self.ty(&[",", ")"])?;
                if is_self {
                    receiver = Some("self: _".to_string());
                } else {
                    let is_mut = self.text(pattern.start) == "mut";
                    let name = pattern.start + usize::from(is_mut);
                    let simple = pattern.len() == 1 + usize::from(is_mut) && self.is_ident(name);
                    let end = self.tokens[pattern.end - 1].end;
                    let bytes = self.tokens[name].start.min(end)..end;
                    params.push(Param {
                        pattern: bytes,
                        name: simple
                            .then(|| self.text(name).to_string())
                            .filter(|n| n != "_"),
                        offset,
                        is_mut,
                        ty,
                    });
                }
            }
            self.eat(",");
        }
        self.pos = end;
        Ok((receiver, params))
    }

    /// The number of tokens in the bracketed group at the cursor.
    fn group_len(&self) -> Result<usize, Error> {
        let mut depth = 0usize;
        for i in self.pos..self.tokens.len() {
            match self.text(i) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(i + 1 - self.pos);
                    }
                }
                _ if depth == 0 => break,
                _ => {}
            }
        }
        Err(self.error("expected a closed group of brackets here"))
    }

    fn group(&mut self) -> Result<Span, Error> {
        let start = self.pos;
        self.pos += self.group_len()?;
        Ok(start..self.pos)
    }

    /// A type, up to the first of `stops`.
    fn ty(&mut self, stops: &[&str]) -> Result<Span, Error> {
        let span = self.until(stops, true)?;
        if span.is_empty() {
            return Err(self.error("expected a type"));
        }
        Ok(span)
    }

    /// Advance to the first of `stops` outside any brackets. In a type,
    /// `<` and `>` are brackets too.
    fn until(&mut self, stops: &[&str], in_type: bool) -> Result<Span, Error> {
        let start = self.pos;
        let mut angles = 0usize;
        while self.pos < self.tokens.len() {
            let text = self.text(self.pos);
            if angles == 0 && stops.contains(&text) {
                return Ok(start..self.pos);
            }
            match text {
                "(" | "[" | "{" => {
                    self.group()?;
                    continue;
                }
                ")" | "]" | "}" => break,
                "<" if in_type => angles += 1,
                ">" if in_type && self.text(self.pos.wrapping_sub(1)) != "-" => {
                    angles = angles.saturating_sub(1)
                }
                _ => {}
            }
            self.pos += 1;
        }
        Err(self.error(format!("expected `{}`", stops[0])))
    }
}
