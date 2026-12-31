# Rust Sharp

Rust with classes and inheritance.

Rust Sharp adds `class` to Rust and translates it to plain Rust, the way C++ began as a translator to C. Everything else is ordinary Rust and is copied through unchanged. The borrow checker still checks all of it.

> **Status:** early and experimental. The language will change. Do not use it for real work yet.

```rust
class Animal {
    name: String;

    pub new(name: &str) {
        self.name = name.to_string();
    }

    pub virtual fn speak(&self) -> String {
        "...".to_string()
    }

    pub fn introduce(&self) -> String {
        format!("{} says {}", self.name, self.speak())
    }
}

class Dog : Animal {
    pub new(name: &str) : base(name) {}

    pub override fn speak(&self) -> String {
        "Woof".to_string()
    }
}

fn main() {
    let pets: Vec<Box<dyn Animal>> = vec![
        Box::new(Animal::new("Thing")),
        Box::new(Dog::new("Rex")),
    ];
    for pet in &pets {
        println!("{}", pet.introduce());
    }
}
```

```text
Thing says ...
Rex says Woof
```

## Try it

You need [Rust](https://rustup.rs) 1.75 or newer.

```sh
git clone https://github.com/poricf/rust-sharp
cd rust-sharp
cargo install --path .

rsharp run examples/animals.rsharp     # compile and run
rsharp build examples/animals.rsharp   # make an executable
rsharp emit examples/animals.rsharp    # see the Rust it becomes
```

## The language

| Write | Meaning |
|---|---|
| `class Dog : Animal { }` | `Dog` inherits the fields and methods of `Animal` |
| `name: String;` | a field; the constructor must set it |
| `legs: u32 = 4;` | a field with a default |
| `new(name: &str) { self.name = ...; }` | the constructor, called as `Dog::new("Rex")` |
| `new(name: &str) : base(name) { }` | runs the base constructor first |
| `virtual fn` | a method that a derived class may replace |
| `override fn` | replaces a `virtual` or `abstract` method |
| `base.speak()` | calls the version from the base class |
| `abstract class`, `abstract fn` | cannot be created; must be overridden |
| `fn` without `self`, `const` | belongs to the class, not to a value |
| `&dyn Animal`, `Box<dyn Animal>` | an `Animal` or anything derived from it |

Good to know:

- `&Animal` means exactly an `Animal`. Use `&dyn Animal` to accept derived classes too.
- A `dyn` value offers the `pub` methods that Rust allows on trait objects, so not generic ones. It does not offer fields.
- In generic bounds, the trait behind `dyn Animal` is called `AnimalClass`: `fn f<T: AnimalClass>(x: T)`.
- `impl Display for Dog { }` and `#[derive(Clone)]` work on classes. They are not inherited.
- A constructor can use the fields of `self`, but not call its methods: the value does not exist yet. rustc checks that every field is set.
- Private works as in Rust: private to the module, not to the class.

## How it works

A class becomes a struct with all its fields, inherited ones included. Each class compiles its own copy of the methods it inherits, so when `introduce` calls `self.speak()` in a `Dog`, it finds the `Dog` version directly. There is no hidden pointer or runtime. The price is more compiled code.

Each class also gets a trait, and `dyn Animal` becomes `dyn AnimalClass`.

`rsharp` remembers where every part of the translation came from, so errors from rustc point at your code:

```text
error[E0381]: this constructor does not set field `legs`
 --> animals.rsharp:5:9
  |
3 |     legs: u32;
  |     ---- field declared here but left uninitialized
4 |
5 |     pub new(name: String) {
  |         ^^^ `self.legs` must have a value when this ends
```

## Not there yet

- Generic classes, such as `class Stack<T>`
- Classes split over several files, or inside a `mod`
- Panic messages that point at the `.rsharp` line instead of the translated one
- Checking whether a `dyn Animal` is a `Dog`
- Cargo projects and editor support

These are good places to help. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Related work

The [`rustpp`](https://crates.io/crates/rustpp) crate offers classes in Rust through macros.

## License

[MIT](LICENSE). Rust Sharp is an independent project. It is not affiliated with or endorsed by the Rust Project or the Rust Foundation.
