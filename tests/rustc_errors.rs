//! What rustc finds is reported at the right place in the `.rsharp` file.
//!
//! The wording is rustc's and changes between versions, so these tests look at
//! places, counts and our own words.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Compile `source`, where `@` marks the place of the only error, and return
/// what `rsharp` prints.
#[track_caller]
fn check(name: &str, source: &str, code: &str) -> String {
    let at = source.find('@').expect("the source marks a position");
    let line = source[..at].matches('\n').count() + 1;
    let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let column = source[start..at].chars().count() + 1;

    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("error_{name}.rsharp"));
    fs::write(&file, source.replacen('@', "", 1)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rsharp"))
        .args(["build", file.to_str().unwrap(), "-o"])
        .arg(file.with_extension("bin"))
        .output()
        .expect("run rsharp");
    let stderr = String::from_utf8(out.stderr).unwrap();

    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.starts_with(&format!("error[{code}]: ")),
        "expected {code} first:\n{stderr}"
    );
    let place = format!("--> {}:{line}:{column}\n", file.display());
    let first = stderr.lines().nth(1).unwrap_or_default();
    assert_eq!(first.trim_start(), place.trim_end(), "{stderr}");
    assert!(stderr.contains("because of 1 error\n"), "{stderr}");
    for ours in ["main.rs", "__"] {
        assert!(!stderr.contains(ours), "{ours} leaked:\n{stderr}");
    }
    stderr
}

#[test]
fn a_mistake_in_an_inherited_method_is_reported_once() {
    check(
        "inherited",
        "class A {\n    pub fn f(&self) -> u8 { self.@nope }\n}\nclass B : A {}\nclass C : B {}\nfn main() {}\n",
        "E0609",
    );
}

#[test]
fn the_borrow_checker_points_at_the_source() {
    let shown = check(
        "moved",
        "class A {}\nclass B : A {}\nfn main() {\n    let b = B::new();\n    drop(b);\n    drop(@b);\n}\n",
        "E0382",
    );
    assert!(shown.contains("5 |     drop(b);"), "{shown}");
}

#[test]
fn a_constructor_must_set_every_field() {
    let shown = check(
        "unset",
        "class A {\n    x: String;\n    pub @new() {}\n}\nfn main() { A::new(); }\n",
        "E0381",
    );
    assert!(
        shown.contains("this constructor does not set field `x`\n"),
        "{shown}"
    );
    assert!(!shown.contains("rsharp emit"), "{shown}");

    let shown = check(
        "sometimes_unset",
        "class A {\n    x: u8;\n    pub @new(b: bool) { if b { self.x = 1; } }\n}\nfn main() { A::new(true); }\n",
        "E0381",
    );
    assert!(shown.contains("field `x` on every path\n"), "{shown}");
}

#[test]
fn constructor_code_is_found_too() {
    check(
        "field_value",
        "class A {\n    x: u8;\n    pub new() { self.x = @\"text\"; }\n}\nfn main() { A::new(); }\n",
        "E0308",
    );
    check(
        "field_default",
        "class A { x: u8 = @\"text\"; }\nclass B : A {}\nfn main() { B::new(); }\n",
        "E0308",
    );
    check(
        "field_type",
        "class A { x: Option<@String<u8>> = None; }\nclass B : A {}\nfn main() { B::new(); }\n",
        "E0107",
    );
}

#[test]
fn calls_to_the_base_are_shown_as_written() {
    check(
        "base_new",
        "class A { new(x: u8) {} }\nclass B : A { new() : @base(1, 2) {} }\nfn main() { B::new(); }\n",
        "E0061",
    );
    check(
        "base_method",
        "class A { pub virtual fn f(&self) {} }\nclass B : A { pub override fn f(&self) { @base.f(1) } }\nfn main() {}\n",
        "E0061",
    );
}

#[test]
fn a_dyn_class_keeps_its_name() {
    let shown = check(
        "dyn_name",
        "class A {}\nfn main() {\n    let a: Box<dyn A> = Box::new(A::new());\n    a.@bark();\n}\n",
        "E0599",
    );
    assert!(shown.contains("Box<dyn A>"), "{shown}");
}

#[test]
fn a_long_mark_shows_its_first_and_last_line() {
    let shown = check(
        "long",
        "fn main() {\n    let _x: u8 = @String::from(\n        \"a\",\n    );\n}\n",
        "E0308",
    );
    assert!(
        shown.contains("2 |     let _x: u8 = String::from(") && shown.contains("4 |     );"),
        "{shown}"
    );
}

#[test]
fn columns_count_characters() {
    check(
        "unicode",
        "// é🦀\r\nfn main() {\r\n\tlet _s = \"é🦀\"; @nope;\r\n}\r\n",
        "E0425",
    );
}
