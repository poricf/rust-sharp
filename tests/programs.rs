//! Compiles and runs real programs with the `rsharp` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn rsharp(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rsharp"))
        .args(args)
        .output()
        .expect("run rsharp")
}

fn write(name: &str, source: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.rsharp"));
    fs::write(&path, source).unwrap();
    path
}

/// Run a program that must compile without a single rustc warning.
fn output(path: &Path) -> String {
    let out = rsharp(&["run", path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn examples_print_what_they_should() {
    let mut count = 0;
    for entry in fs::read_dir("examples").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "rsharp") {
            let expected = fs::read_to_string(path.with_extension("out")).unwrap();
            assert_eq!(output(&path), expected, "{}", path.display());
            count += 1;
        }
    }
    assert!(count > 0);
}

#[test]
fn base_calls_climb_one_level_at_a_time() {
    let path = write(
        "base_calls",
        r#"
class A {
    pub virtual fn path(&self) -> String { "A".to_string() }
}
class B : A {
    pub override fn path(&self) -> String { format!("{}B", base.path()) }
}
class C : B {
    pub fn plain(&self) -> String { base.path() }
}
class D : C {
    pub override fn path(&self) -> String { format!("{}D", base.path()) }
}
fn main() {
    println!("{} {}", D::new().path(), D::new().plain());
}
"#,
    );
    assert_eq!(output(&path), "ABD AB\n");
}

#[test]
fn inherited_code_reaches_the_statics_of_its_own_class() {
    let path = write(
        "statics",
        r#"
class Counter {
    const STEP: u32 = 5;
    count: u32 = Self_start();
    fn double(n: u32) -> u32 { n * 2 }
    pub fn bump(&mut self) -> u32 {
        self.count += Self::double(Self::STEP);
        self.count
    }
}
class Loud : Counter {
    const STEP: &'static str = "unrelated";
    pub fn shout(&mut self) -> String { format!("{}! {}", self.bump(), Self::STEP) }
}
#[allow(non_snake_case)]
fn Self_start() -> u32 { 1 }
fn main() {
    println!("{}", Loud::new().shout());
}
"#,
    );
    assert_eq!(output(&path), "11! unrelated\n");
}

#[test]
fn a_dyn_value_offers_inherited_methods_and_upcasts_when_boxed() {
    let path = write(
        "dyn_values",
        r#"
use std::collections::HashMap;
abstract class Store {
    pub abstract fn put(&mut self, entry: (u8, u8), extra: HashMap<u8, Vec<u8>>) -> usize;
    pub fn twice(&mut self) -> usize {
        self.put((1, 2), HashMap::new());
        self.put((3, 4), HashMap::new())
    }
    // Neither can be called through `dyn`, but both are inherited.
    pub fn each<F: FnMut(usize)>(&self, mut f: F) { f(7) }
    pub fn boxed(self) -> Box<Self> where Self: Sized { Box::new(self) }
}
class Memory : Store {
    sizes: Vec<usize> = Vec::new();
    pub override fn put(&mut self, (a, b): (u8, u8), mut extra: HashMap<u8, Vec<u8>>) -> usize {
        extra.insert(a, vec![b]);
        self.sizes.push(extra.len());
        self.sizes.len()
    }
}
fn use_it(store: &mut dyn Store) -> usize { store.twice() }
fn main() {
    let mut memory = Memory::new().boxed();
    memory.each(|n| println!("{n}"));
    println!("{}", use_it(memory.as_mut()));
    let mut store: Box<dyn Store> = memory;
    println!("{}", store.twice());
}
"#,
    );
    assert_eq!(output(&path), "7\n2\n4\n");
}

#[test]
fn a_base_with_drop_can_be_inherited() {
    let path = write(
        "drops",
        r#"
class Guard {
    name: String;
    new(name: &str) { self.name = name.to_string(); }
}
impl Drop for Guard {
    fn drop(&mut self) { println!("drop {}", self.name); }
}
class Special : Guard {
    pub new() : base("special") {}
    pub fn name(&self) -> &str { &self.name }
}
fn main() {
    let _guard = Guard::new("plain");
    println!("{}", Special::new().name());
}
"#,
    );
    assert_eq!(output(&path), "special\ndrop plain\n");
}

#[test]
fn a_method_can_borrow_two_fields_at_once() {
    let path = write(
        "borrows",
        r#"
class Totals {
    items: Vec<u32> = vec![1, 2, 3];
    sum: u32 = 0;
    apply: fn(u32) -> u32 = |n| n * 10;
    pub fn add(&mut self) -> u32 {
        for item in &self.items { self.sum += (self.apply)(*item); }
        self.sum
    }
}
class More : Totals {
    pub new() { self.items.push(4); self.sum = self.items.len() as u32; }
}
fn main() { println!("{}", More::new().add()); }
"#,
    );
    assert_eq!(output(&path), "104\n");
}

#[test]
fn plain_rust_is_unchanged() {
    let source = r##"
// class Comment { }
macro_rules! m { ($class:ident) => { $class }; }
fn main() {
    let class = "class Text {"; /* class Block : X { */
    let _ = (class, r#"class Raw { "" "#, 'x', b'{');
}
"##;
    assert_eq!(rust_sharp::transpile(source).unwrap(), source);
}

#[test]
fn rustc_still_checks_the_program() {
    let path = write(
        "unset_field",
        "class A { x: String; pub new() {} }\nfn main() { A::new(); }\n",
    );
    let out = rsharp(&["run", path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("__self_x") && stderr.contains("isn't initialized"),
        "{stderr}"
    );
}

#[test]
fn the_exit_code_and_arguments_pass_through() {
    let path = write(
        "exit",
        "fn main() { std::process::exit(std::env::args().count() as i32); }",
    );
    let out = rsharp(&["run", path.to_str().unwrap(), "a", "b"]);
    assert_eq!(out.status.code(), Some(3));
}
