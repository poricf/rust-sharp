//! Just enough JSON to read what rustc writes.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// `None` if `text` is not exactly one JSON value.
    pub fn parse(text: &str) -> Option<Json> {
        let mut parser = Parser { rest: text };
        let value = parser.value(0)?;
        parser.skip_space();
        parser.rest.is_empty().then_some(value)
    }

    /// The member `key` of an object, or `Null`.
    pub fn get(&self, key: &str) -> &Json {
        let Json::Object(members) = self else {
            return &Json::Null;
        };
        let found = members.iter().find(|(k, _)| k == key);
        found.map_or(&Json::Null, |(_, v)| v)
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn index(&self) -> Option<usize> {
        match self {
            Json::Number(n) => Some(*n as usize),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        *self == Json::Bool(true)
    }

    pub fn items(&self) -> &[Json] {
        match self {
            Json::Array(items) => items,
            _ => &[],
        }
    }
}

/// Deeper input is refused instead of overflowing the stack.
const MAX_DEPTH: usize = 200;

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn eat(&mut self, text: &str) -> bool {
        self.skip_space();
        let rest = self.rest.strip_prefix(text);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        if self.eat("null") {
            Some(Json::Null)
        } else if self.eat("true") {
            Some(Json::Bool(true))
        } else if self.eat("false") {
            Some(Json::Bool(false))
        } else if self.eat("\"") {
            self.string().map(Json::String)
        } else if self.eat("[") {
            let mut items = Vec::new();
            if self.eat("]") {
                return Some(Json::Array(items));
            }
            loop {
                items.push(self.value(depth + 1)?);
                if self.eat("]") {
                    return Some(Json::Array(items));
                }
                self.eat(",").then_some(())?;
            }
        } else if self.eat("{") {
            let mut members = Vec::new();
            if self.eat("}") {
                return Some(Json::Object(members));
            }
            loop {
                self.eat("\"").then_some(())?;
                let key = self.string()?;
                self.eat(":").then_some(())?;
                members.push((key, self.value(depth + 1)?));
                if self.eat("}") {
                    return Some(Json::Object(members));
                }
                self.eat(",").then_some(())?;
            }
        } else {
            let is_number = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
            let len = self.rest.find(|c| !is_number(c));
            let (number, rest) = self.rest.split_at(len.unwrap_or(self.rest.len()));
            self.rest = rest;
            number.parse().ok().map(Json::Number)
        }
    }

    /// The rest of a string, after its opening quote.
    fn string(&mut self) -> Option<String> {
        let mut out = String::new();
        loop {
            let at = self.rest.find(['"', '\\'])?;
            out.push_str(&self.rest[..at]);
            let is_end = self.rest[at..].starts_with('"');
            self.rest = &self.rest[at + 1..];
            if is_end {
                return Some(out);
            }
            let escape = self.rest.chars().next()?;
            self.rest = &self.rest[escape.len_utf8()..];
            out.push(match escape {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => self.unicode()?,
                other => other,
            });
        }
    }

    /// The digits after `\u`, and the second half of a surrogate pair.
    fn unicode(&mut self) -> Option<char> {
        let first = self.hex()?;
        if !(0xD800..0xDC00).contains(&first) {
            return char::from_u32(first);
        }
        self.rest = self.rest.strip_prefix("\\u")?;
        let second = self.hex()?.checked_sub(0xDC00)?;
        char::from_u32(0x10000 + ((first - 0xD800) << 10) + second)
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.rest.get(..4)?;
        self.rest = &self.rest[4..];
        u32::from_str_radix(digits, 16).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_kind_of_value() {
        let json = Json::parse(r#" {"a": [1, -2.5, true, null], "b": {}, "c": []} "#).unwrap();
        let a = json.get("a").items();
        assert_eq!(a[0].index(), Some(1));
        assert_eq!(a[1], Json::Number(-2.5));
        assert!(a[2].is_true());
        assert_eq!(a[3], Json::Null);
        assert_eq!(json.get("b"), &Json::Object(vec![]));
        assert_eq!(json.get("missing").get("deeper"), &Json::Null);
    }

    #[test]
    fn reads_escapes() {
        let json = Json::parse(r#""a\"\\\/\n\u00e9\ud83e\udd80é""#).unwrap();
        assert_eq!(json.str(), Some("a\"\\/\né🦀é"));
    }

    #[test]
    fn refuses_what_is_not_json() {
        for text in ["", "{", "[1,]", "\"open", "nope", "1 2", r#""\ud83e""#] {
            assert_eq!(Json::parse(text), None, "{text}");
        }
        assert_eq!(Json::parse(&"[".repeat(100_000)), None);
    }
}
