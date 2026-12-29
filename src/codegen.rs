//! Writes the Rust for each class.
//!
//! A class becomes a struct with every field, inherited ones included. Each
//! concrete class compiles its own copy of the methods it inherits, so
//! `self.speak()` in a base method finds the override without a lookup table.
//! A trait per class, `AnimalClass` for `Animal`, is what `dyn Animal` means.

use crate::lexer::{Kind, Token};
use crate::parser::{Class, Ctor, Dispatch, Field, Method, Param, Span};
use crate::Error;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

const ALLOW: &str = "#[allow(dead_code, non_snake_case, clippy::all)]\n";

pub fn generate(src: &str, tokens: &[Token], classes: &[Class]) -> Result<String, Error> {
    let mut by_name = HashMap::new();
    for class in classes {
        if by_name.insert(class.name.as_str(), class).is_some() {
            let message = format!("class `{}` is defined twice", class.name);
            return Err(Error::new(class.offset, message));
        }
    }
    let gen = Gen {
        src,
        tokens,
        classes: by_name,
    };
    for class in classes {
        gen.check(class)?;
    }

    let mut out = String::new();
    let mut next = 0;
    let mut copied = 0;
    for class in classes {
        let start = tokens[class.span.start].start;
        out.push_str(&gen.render_from(copied, next..class.span.start, start, &Scope::Outside)?);
        out.push_str(&gen.class(class)?);
        next = class.span.end;
        copied = tokens[next - 1].end;
    }
    out.push_str(&gen.render_from(copied, next..tokens.len(), src.len(), &Scope::Outside)?);
    Ok(out)
}

/// Where a piece of source is being copied to.
enum Scope<'a> {
    Outside,
    /// A constructor's arguments to `base(...)`, or a field default.
    BeforeFields,
    Ctor(&'a Class),
    Method {
        /// The class the code was written in.
        owner: &'a Class,
        /// The class this copy is for.
        target: &'a Class,
        /// The base methods that copy calls, as (class, method).
        base_calls: &'a RefCell<BTreeSet<(String, String)>>,
    },
}

struct Gen<'a> {
    src: &'a str,
    tokens: &'a [Token],
    classes: HashMap<&'a str, &'a Class>,
}

impl<'a> Gen<'a> {
    fn base(&self, class: &Class) -> Option<&'a Class> {
        let base = class.base.as_ref()?;
        self.classes.get(base.name.as_str()).copied()
    }

    /// The class itself, then its base, up to the root.
    fn chain(&self, class: &'a Class) -> Vec<&'a Class> {
        std::iter::successors(Some(class), |c| self.base(c)).collect()
    }

    fn ancestors(&self, class: &'a Class) -> Vec<&'a Class> {
        self.chain(class).split_off(1)
    }

    /// The nearest definition of a method, starting at `class`.
    fn find(&self, class: &'a Class, name: &str) -> Option<(&'a Class, &'a Method)> {
        self.chain(class).into_iter().find_map(|c| {
            let method = c.methods.iter().find(|m| m.name == name);
            method.filter(|m| m.receiver.is_some()).map(|m| (c, m))
        })
    }

    /// The class that first declared a method, whose visibility it keeps.
    fn origin(&self, class: &'a Class, name: &str) -> Option<(&'a Class, &'a Method)> {
        self.chain(class).into_iter().rev().find_map(|c| {
            let method = c.methods.iter().find(|m| m.name == name);
            method.filter(|m| m.receiver.is_some()).map(|m| (c, m))
        })
    }

    /// All fields, the root's first.
    fn fields(&self, class: &'a Class) -> Vec<&'a Field> {
        let chain = self.chain(class);
        chain.into_iter().rev().flat_map(|c| &c.fields).collect()
    }

    /// The name of every method an instance has, the root's first.
    fn method_names(&self, class: &'a Class) -> Vec<&'a str> {
        let mut names = Vec::new();
        for c in self.chain(class).into_iter().rev() {
            for m in c.methods.iter().filter(|m| m.receiver.is_some()) {
                if !names.contains(&m.name.as_str()) {
                    names.push(&m.name);
                }
            }
        }
        names
    }

    // ---- checks -------------------------------------------------------

    fn check(&self, class: &'a Class) -> Result<(), Error> {
        self.check_base(class)?;
        self.check_fields(class)?;
        for (i, method) in class.methods.iter().enumerate() {
            if class.methods[..i].iter().any(|m| m.name == method.name) {
                let message = format!("method `{}` is defined twice", method.name);
                return Err(Error::new(method.offset, message));
            }
            if class.ctor.is_some() && method.name == "new" {
                let message = "`fn new` clashes with the constructor";
                return Err(Error::new(method.offset, message));
            }
            self.check_method(class, method)?;
        }
        if !class.is_abstract {
            for name in self.method_names(class) {
                let (owner, method) = self.find(class, name).expect("listed above");
                if method.dispatch == Dispatch::Abstract {
                    let message = format!(
                        "class `{}` must override `{name}`, which is abstract in `{}`",
                        class.name, owner.name
                    );
                    return Err(Error::new(class.offset, message));
                }
            }
        }
        self.check_ctor(class)
    }

    fn check_base(&self, class: &'a Class) -> Result<(), Error> {
        let mut seen = vec![class.name.as_str()];
        let mut current = class;
        while let Some(base) = &current.base {
            let Some(next) = self.classes.get(base.name.as_str()) else {
                let message = format!("there is no class `{}` in this file", base.name);
                return Err(Error::new(base.offset, message));
            };
            if seen.contains(&next.name.as_str()) {
                let message = format!("class `{}` inherits from itself", next.name);
                return Err(Error::new(class.offset, message));
            }
            seen.push(&next.name);
            current = next;
        }
        Ok(())
    }

    fn check_fields(&self, class: &'a Class) -> Result<(), Error> {
        for (i, field) in class.fields.iter().enumerate() {
            let inherited = self.ancestors(class).into_iter();
            let mut earlier = class.fields[..i]
                .iter()
                .chain(inherited.flat_map(|c| &c.fields));
            if earlier.any(|f| f.name == field.name) {
                let message = format!(
                    "class `{}` already has a field `{}`",
                    class.name, field.name
                );
                return Err(Error::new(field.offset, message));
            }
        }
        Ok(())
    }

    fn check_method(&self, class: &'a Class, method: &Method) -> Result<(), Error> {
        let fail = |message: String| Err(Error::new(method.offset, message));
        let name = &method.name;
        if method.dispatch == Dispatch::Abstract && !class.is_abstract {
            return fail(format!(
                "`{name}` is abstract, so class `{}` must be abstract too",
                class.name
            ));
        }
        if method.receiver.is_none() {
            return Ok(());
        }
        let inherited = self.base(class).and_then(|b| self.find(b, name));
        match (inherited, method.dispatch) {
            (None, Dispatch::Override) => {
                fail(format!("there is no base method `{name}` to override"))
            }
            (None, _) => Ok(()),
            (Some((owner, base)), Dispatch::Override) => {
                if base.dispatch == Dispatch::Plain {
                    return fail(format!(
                        "`{name}` is not `virtual` in `{}`, so it cannot be overridden",
                        owner.name
                    ));
                }
                let (_, origin) = self.origin(class, name).expect("found above");
                if !method.vis.is_empty() && method.vis != origin.vis {
                    return fail(format!(
                        "`{name}` must keep the visibility of the base method"
                    ));
                }
                Ok(())
            }
            (Some((owner, _)), _) => fail(format!(
                "`{name}` already exists in `{}`; write `override fn {name}` to replace it",
                owner.name
            )),
        }
    }

    fn check_ctor(&self, class: &'a Class) -> Result<(), Error> {
        let base_params = self
            .base(class)
            .and_then(|b| b.ctor.as_ref())
            .is_some_and(|c| !c.params.is_empty());
        let Some(ctor) = &class.ctor else {
            if let Some(field) = class.fields.iter().find(|f| f.default.is_none()) {
                let message = format!(
                    "field `{}` needs a default, or class `{}` needs a constructor `new(...)`",
                    field.name, class.name
                );
                return Err(Error::new(field.offset, message));
            }
            if base_params {
                let message = format!(
                    "class `{}` needs a constructor that calls `base(...)`",
                    class.name
                );
                return Err(Error::new(class.offset, message));
            }
            return Ok(());
        };
        if class.base.is_none() && ctor.base_args.is_some() {
            let message = format!("class `{}` has no base class", class.name);
            return Err(Error::new(ctor.offset, message));
        }
        if base_params && ctor.base_args.is_none() {
            let message = "this constructor must call `: base(...)`";
            return Err(Error::new(ctor.offset, message));
        }
        Ok(())
    }

    // ---- output -------------------------------------------------------

    fn class(&self, class: &'a Class) -> Result<String, Error> {
        let mut out = String::new();
        let vis = spaced(&class.vis);
        let name = &class.name;
        if class.is_abstract {
            // No values, so an abstract class cannot be created.
            let _ = writeln!(out, "{vis}enum {name} {{}}\n");
        } else {
            let _ = writeln!(out, "{vis}struct {name} {{");
            for f in self.fields(class) {
                let ty = self.render(f.ty.clone(), &Scope::Outside)?;
                push_lead(&mut out, &f.lead);
                let _ = writeln!(out, "    {}{}: {ty},", spaced(&f.vis), f.name);
            }
            out.push_str("}\n\n");
        }

        let _ = writeln!(out, "{ALLOW}impl {name} {{");
        self.ctor(&mut out, class)?;
        let base_calls = RefCell::new(BTreeSet::new());
        let own = Scope::Method {
            owner: class,
            target: class,
            base_calls: &base_calls,
        };
        for c in &class.consts {
            push_lead(&mut out, &c.lead);
            let _ = writeln!(out, "    {}", self.render(c.span.clone(), &own)?);
        }
        for m in class.methods.iter().filter(|m| m.receiver.is_none()) {
            self.method(&mut out, m, &m.name, &m.vis, &own)?;
        }
        if !class.is_abstract {
            self.instance_methods(&mut out, class, &base_calls)?;
        }
        out.push_str("}\n\n");

        self.class_trait(&mut out, class)?;
        if !class.is_abstract {
            for c in self.chain(class) {
                self.trait_impl(&mut out, class, c)?;
            }
        }
        out.truncate(out.trim_end().len());
        Ok(out)
    }

    /// `new` builds the value. `__new` computes the fields, so a derived
    /// class can run its base's constructor without a base value.
    fn ctor(&self, out: &mut String, class: &'a Class) -> Result<(), Error> {
        let implicit = Ctor {
            lead: String::new(),
            vis: "pub".to_string(),
            offset: class.offset,
            params: Vec::new(),
            base_args: None,
            body: 0..0,
        };
        let has_new = class.methods.iter().any(|m| m.name == "new");
        let ctor = class.ctor.as_ref().unwrap_or(&implicit);
        let fields = self.fields(class);

        if !class.is_abstract && !has_new {
            push_lead(out, &ctor.lead);
            let params = self.params(&ctor.params, false)?;
            let args = arg_names(&ctor.params);
            let locals: String = fields
                .iter()
                .map(|f| format!("__self_{}, ", f.name))
                .collect();
            let inits: Vec<_> = fields
                .iter()
                .map(|f| format!("{0}: __self_{0}", f.name))
                .collect();
            let _ = writeln!(
                out,
                "    {}fn new({params}) -> Self {{\n        let ({locals}) = Self::__new({args});\n        Self {{ {} }}\n    }}\n",
                spaced(&ctor.vis),
                inits.join(", ")
            );
        }

        let mut types = String::new();
        for f in &fields {
            let _ = write!(types, "{}, ", self.render(f.ty.clone(), &Scope::Outside)?);
        }
        let params = self.params(&ctor.params, true)?;
        let _ = writeln!(
            out,
            "    #[allow(unused_mut, unused_assignments)]\n    fn __new({params}) -> ({types}) {{"
        );
        if let Some(base) = self.base(class) {
            let args = match &ctor.base_args {
                Some(span) => self.render(span.clone(), &Scope::BeforeFields)?,
                None => String::new(),
            };
            let locals: String = self
                .fields(base)
                .iter()
                .map(|f| format!("mut __self_{}, ", f.name))
                .collect();
            let _ = writeln!(
                out,
                "        let ({locals}) = {}::__new({args});",
                base.name
            );
        }
        for f in &class.fields {
            let ty = self.render(f.ty.clone(), &Scope::Outside)?;
            let _ = write!(out, "        let mut __self_{}: {ty}", f.name);
            if let Some(default) = &f.default {
                let value = self.render(default.clone(), &Scope::BeforeFields)?;
                let _ = write!(out, " = {value}");
            }
            out.push_str(";\n");
        }
        if !ctor.body.is_empty() {
            let body = self.render(ctor.body.clone(), &Scope::Ctor(class))?;
            let _ = writeln!(out, "        {body}");
        }
        let locals: String = fields
            .iter()
            .map(|f| format!("__self_{}, ", f.name))
            .collect();
        let _ = writeln!(out, "        ({locals})\n    }}\n");
        Ok(())
    }

    /// The active version of every method, then each base version that a
    /// `base.method()` call reaches.
    fn instance_methods(
        &self,
        out: &mut String,
        class: &'a Class,
        base_calls: &RefCell<BTreeSet<(String, String)>>,
    ) -> Result<(), Error> {
        for name in self.method_names(class) {
            let (owner, method) = self.find(class, name).expect("listed above");
            let (_, origin) = self.origin(class, name).expect("listed above");
            let scope = Scope::Method {
                owner,
                target: class,
                base_calls,
            };
            self.method(out, method, name, &origin.vis, &scope)?;
        }
        let mut done = BTreeSet::new();
        loop {
            let next = base_calls.borrow().difference(&done).next().cloned();
            let Some((owner_name, name)) = next else {
                return Ok(());
            };
            let owner = self.classes[owner_name.as_str()];
            let (_, method) = self.find(owner, &name).expect("resolved by the call");
            let scope = Scope::Method {
                owner,
                target: class,
                base_calls,
            };
            self.method(out, method, &base_name(owner, &name), "", &scope)?;
            done.insert((owner_name, name));
        }
    }

    fn method(
        &self,
        out: &mut String,
        method: &Method,
        name: &str,
        vis: &str,
        scope: &Scope<'a>,
    ) -> Result<(), Error> {
        let body = method
            .body
            .clone()
            .expect("abstract methods are not written");
        push_lead(out, &method.lead);
        let signature = self.render(method.signature.clone(), scope)?;
        let body = self.render(body, scope)?;
        let qualifiers = &method.qualifiers;
        let _ = writeln!(
            out,
            "    {}{qualifiers}fn {name}{signature} {body}\n",
            spaced(vis)
        );
        Ok(())
    }

    /// The methods `class` adds that a `dyn` value can offer.
    fn dyn_methods(&self, class: &'a Class) -> impl Iterator<Item = &'a Method> + '_ {
        class
            .methods
            .iter()
            .filter(|m| m.dispatch != Dispatch::Override && m.vis == "pub" && self.is_dyn_safe(m))
    }

    fn is_dyn_safe(&self, m: &Method) -> bool {
        let types = m.params.iter().map(|p| &p.ty).chain(&m.ret);
        matches!(m.receiver.as_deref(), Some("&self" | "&mut self"))
            && !m.is_generic
            && m.qualifiers.trim_start_matches("const ").is_empty()
            && !types
                .flat_map(|t| t.clone())
                .any(|i| matches!(self.text(i), "Self" | "impl"))
    }

    fn class_trait(&self, out: &mut String, class: &'a Class) -> Result<(), Error> {
        let supertrait = match self.base(class) {
            Some(base) => format!(": {}", trait_name(&base.name)),
            None => String::new(),
        };
        let vis = spaced(&class.vis);
        let _ = writeln!(
            out,
            "{ALLOW}{vis}trait {}{supertrait} {{",
            trait_name(&class.name)
        );
        for m in self.dyn_methods(class) {
            let _ = writeln!(out, "    {};", self.dyn_signature(m)?);
        }
        out.push_str("}\n\n");
        Ok(())
    }

    fn trait_impl(&self, out: &mut String, class: &Class, of: &'a Class) -> Result<(), Error> {
        let name = &class.name;
        let _ = writeln!(out, "{ALLOW}impl {} for {name} {{", trait_name(&of.name));
        for m in self.dyn_methods(of) {
            let args = arg_names(&m.params);
            let signature = self.dyn_signature(m)?;
            let _ = writeln!(
                out,
                "    {signature} {{ {name}::{}(self, {args}) }}",
                m.name
            );
        }
        out.push_str("}\n\n");
        Ok(())
    }

    fn dyn_signature(&self, m: &Method) -> Result<String, Error> {
        let mut out = String::new();
        for cfg in &m.cfgs {
            let _ = write!(out, "{} ", self.render(cfg.clone(), &Scope::Outside)?);
        }
        let receiver = m.receiver.as_deref().unwrap_or_default();
        let params = self.params(&m.params, false)?;
        let _ = write!(out, "fn {}({receiver}, {params})", m.name);
        if let Some(ret) = &m.ret {
            let _ = write!(out, " -> {}", self.render(ret.clone(), &Scope::Outside)?);
        }
        Ok(out)
    }

    fn params(&self, params: &[Param], keep_mut: bool) -> Result<String, Error> {
        let mut out = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ty = self.render(p.ty.clone(), &Scope::Outside)?;
            let prefix = if keep_mut && p.is_mut { "mut " } else { "" };
            out.push(format!("{prefix}{}: {ty}", arg_name(i, p)));
        }
        Ok(out.join(", "))
    }

    // ---- copying source -----------------------------------------------

    fn text(&self, i: usize) -> &'a str {
        self.tokens.get(i).map_or("", |t| &self.src[t.start..t.end])
    }

    fn is_ident(&self, i: usize) -> bool {
        self.tokens.get(i).is_some_and(|t| t.kind == Kind::Ident)
    }

    fn render(&self, span: Span, scope: &Scope<'a>) -> Result<String, Error> {
        if span.is_empty() {
            return Ok(String::new());
        }
        let start = self.tokens[span.start].start;
        let end = self.tokens[span.end - 1].end;
        self.render_from(start, span, end, scope)
    }

    /// Copy the source from byte `from` to byte `to`, replacing what `scope`
    /// gives a meaning to. `span` is the tokens in between.
    fn render_from(
        &self,
        from: usize,
        span: Span,
        to: usize,
        scope: &Scope<'a>,
    ) -> Result<String, Error> {
        let mut out = String::new();
        let mut copied = from;
        let mut i = span.start;
        while i < span.end {
            if let Some((text, len)) = self.replace(i, scope)? {
                out.push_str(&self.src[copied..self.tokens[i].start]);
                out.push_str(&text);
                copied = self.tokens[i + len - 1].end;
                i += len;
            } else {
                i += 1;
            }
        }
        out.push_str(&self.src[copied..to]);
        Ok(out)
    }

    /// The replacement for the tokens at `i`, and how many it covers.
    fn replace(&self, i: usize, scope: &Scope<'a>) -> Result<Option<(String, usize)>, Error> {
        if !self.is_ident(i) || (i > 0 && self.text(i - 1) == ".") {
            return Ok(None);
        }
        let word = self.text(i);
        if word == "dyn" && self.classes.contains_key(self.text(i + 1)) && !self.is_path(i + 2) {
            return Ok(Some((format!("dyn {}", trait_name(self.text(i + 1))), 2)));
        }
        let fail = |message: String| Err(Error::new(self.tokens[i].start, message));
        match scope {
            Scope::Outside => Ok(None),
            Scope::BeforeFields if word == "self" => {
                fail("`self` does not exist yet at this point".to_string())
            }
            Scope::BeforeFields => Ok(None),
            Scope::Ctor(class) => match word {
                "return" => fail("`return` is not supported in a constructor".to_string()),
                "self" => {
                    let name = self.text(i + 2);
                    let is_field = self.text(i + 1) == "."
                        && self.text(i + 3) != "("
                        && self.fields(class).iter().any(|f| f.name == name);
                    if is_field {
                        return Ok(Some((format!("__self_{name}"), 3)));
                    }
                    fail(format!(
                        "a constructor can only use the fields of `self`; class `{}` is not built yet",
                        class.name
                    ))
                }
                _ => Ok(None),
            },
            Scope::Method {
                owner,
                target,
                base_calls,
            } => match word {
                "base" if owner.base.is_some() && self.text(i + 1) == "." => {
                    let name = self.text(i + 2);
                    let found = self.base(owner).and_then(|b| self.find(b, name));
                    let Some((from, method)) = found else {
                        return fail(format!(
                            "there is no base method `{name}`; inherited fields are on `self`"
                        ));
                    };
                    if method.dispatch == Dispatch::Abstract {
                        return fail(format!("`{name}` is abstract in `{}`", from.name));
                    }
                    let (active, _) = self.find(target, name).expect("inherited");
                    if active.name == from.name {
                        return Ok(Some((format!("self.{name}"), 3)));
                    }
                    let call = format!("self.{}", base_name(from, name));
                    base_calls
                        .borrow_mut()
                        .insert((from.name.clone(), name.to_string()));
                    Ok(Some((call, 3)))
                }
                // A copied body must still reach the statics of the class it
                // was written in.
                "Self" if self.is_path(i + 1) => {
                    let name = self.text(i + 3);
                    let declares = |c: &&Class| {
                        c.consts.iter().any(|k| k.name == name)
                            || c.methods
                                .iter()
                                .any(|m| m.receiver.is_none() && m.name == name)
                    };
                    let from = self.chain(owner).into_iter().find(declares);
                    Ok(from
                        .filter(|c| c.name != target.name)
                        .map(|c| (c.name.clone(), 1)))
                }
                _ => Ok(None),
            },
        }
    }

    fn is_path(&self, i: usize) -> bool {
        self.text(i) == ":" && self.text(i + 1) == ":"
    }
}

fn trait_name(class: &str) -> String {
    format!("{class}Class")
}

fn base_name(owner: &Class, method: &str) -> String {
    format!("__base_{}_{method}", owner.name)
}

fn arg_name(i: usize, p: &Param) -> String {
    p.name.clone().unwrap_or_else(|| format!("__arg{i}"))
}

fn arg_names(params: &[Param]) -> String {
    let names: Vec<_> = params
        .iter()
        .enumerate()
        .map(|(i, p)| arg_name(i, p))
        .collect();
    names.join(", ")
}

fn spaced(word: &str) -> String {
    if word.is_empty() {
        String::new()
    } else {
        format!("{word} ")
    }
}

/// Comments and attributes, on their own lines: a line comment would hide
/// whatever followed it.
fn push_lead(out: &mut String, lead: &str) {
    if !lead.is_empty() {
        let _ = writeln!(out, "    {lead}");
    }
}
