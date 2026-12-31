//! Every mistake gets a message at the right place.

/// `source` marks where the error belongs with `@`.
fn check(source: &str, message: &str) {
    let at = source.find('@').expect("the source marks a position");
    let line = source[..at].matches('\n').count() + 1;
    let column = at - source[..at].rfind('\n').map_or(0, |i| i + 1) + 1;
    let error = rust_sharp::transpile(&source.replacen('@', "", 1)).unwrap_err();
    assert_eq!(error.message(), message);
    assert_eq!((error.line(), error.column()), (line, column), "{message}");
}

#[test]
fn inheritance() {
    check("class A : @B {}", "there is no class `B` in this file");
    check(
        "class @A : B {}\nclass B : A {}",
        "class `A` inherits from itself",
    );
    check("class A {}\nclass @A {}", "class `A` is defined twice");
    check(
        "class A {}\nclass B {}\nclass C : A@, B {}",
        "a class has one base class; implement traits with `impl Trait for Class`",
    );
    check("class A@<T> {}", "generic classes are not supported yet");
    check(
        "mod m {\n  @class A {}\n}",
        "a class must be at the top level of the file",
    );
}

#[test]
fn fields() {
    check(
        "class A { x: u8 = 0; }\nclass B : A { @x: u8 = 0; }",
        "class `B` already has a field `x`",
    );
    check(
        "class A { @x: u8; }",
        "field `x` needs a default, or class `A` needs a constructor `new(...)`",
    );
    check("class A { x: u8@, }", "fields in a class end with `;`");
    check("class A { x: @= 1; }", "expected a type");
}

#[test]
fn methods() {
    check(
        "class A { fn f(&self) {} }\nclass B : A { override fn @f(&self) {} }",
        "`f` is not `virtual` in `A`, so it cannot be overridden",
    );
    check(
        "class A { virtual fn f(&self) {} }\nclass B : A { fn @f(&self) {} }",
        "`f` already exists in `A`; write `override fn f` to replace it",
    );
    check(
        "class A { override fn @f(&self) {} }",
        "there is no base method `f` to override",
    );
    check(
        "class A { pub virtual fn f(&self) {} }\nclass B : A { pub(crate) override fn @f(&self) {} }",
        "`f` must keep the visibility of the base method",
    );
    check(
        "class A { virtual fn @f() {} }",
        "a method without `self` cannot be overridden",
    );
    check(
        "class A {}\nclass B : A { fn f(&self) { @base.g(); } }",
        "there is no base method `g`; inherited fields are on `self`",
    );
    check("class A { fn @f(&self); }", "this method needs a body");
    check("class A { fn f(&self, x: @) {} }", "expected a type");
    check("class A { fn f(&self) -> @{} }", "expected a type");
}

#[test]
fn abstract_classes() {
    check(
        "abstract class A { abstract fn f(&self); }\nclass @B : A {}",
        "class `B` must override `f`, which is abstract in `A`",
    );
    check(
        "class A { abstract fn @f(&self); }",
        "`f` is abstract, so class `A` must be abstract too",
    );
    check(
        "abstract class A { abstract fn f(&self); }\nclass B : A { override fn f(&self) { @base.f() } }",
        "`f` is abstract in `A`",
    );
}

#[test]
fn constructors() {
    check(
        "class A { x: u8; new(x: u8) { self.x = x; } }\nclass B : A { @new() {} }",
        "this constructor must call `: base(...)`",
    );
    check(
        "class A { x: u8; new(x: u8) { self.x = x; } }\nclass @B : A {}",
        "class `B` needs a constructor that calls `base(...)`",
    );
    check(
        "class A { @new() : base() {} }",
        "class `A` has no base class",
    );
    check(
        "class A { new() { @self.f(); } fn f(&self) {} }",
        "a constructor can only use the fields of `self`; class `A` is not built yet",
    );
    check(
        "class A { new() { @return; } }",
        "`return` is not supported in a constructor",
    );
    check(
        "class A { new() {} fn @new() {} }",
        "`fn new` clashes with the constructor",
    );
}

#[test]
fn unfinished_files() {
    check("class @A { x: u8 = 0;", "this class is never closed");
    check("fn main() { @\"oops }", "this literal is never closed");
    check(
        "class A { fn f(&self) @{ ",
        "expected a closed group of brackets here",
    );
}

#[test]
fn never_panics_on_a_truncated_file() {
    for name in ["animals", "shapes"] {
        let source = std::fs::read_to_string(format!("examples/{name}.rsharp")).unwrap();
        for (end, _) in source.char_indices() {
            let _ = rust_sharp::transpile(&source[..end]);
        }
    }
}
