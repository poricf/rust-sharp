# Contributing

Bug reports, ideas and pull requests are welcome. You do not need to be a compiler expert.

## Start

```sh
git clone https://github.com/poricf/rust-sharp
cd rust-sharp
cargo test
```

There are no dependencies apart from Rust.

| File | Job |
|---|---|
| `src/lexer.rs` | splits the source into tokens |
| `src/parser.rs` | finds the classes and their members |
| `src/codegen.rs` | checks the classes and writes the Rust |
| `src/source_map.rs` | remembers which source the Rust came from |
| `src/main.rs` | the `rsharp` command |
| `src/report.rs` | shows rustc's errors on the source |
| `src/json.rs` | reads the JSON that rustc writes |
| `tests/programs.rs` | compiles and runs real programs |
| `tests/errors.rs` | checks every error message and its position |
| `tests/rustc_errors.rs` | checks where errors from rustc are shown |
| `examples/` | programs with their expected output |

`rsharp emit FILE` shows the Rust that a program becomes. It is the quickest way to understand a bug.

## Report a bug

Open an issue with the smallest `.rsharp` program that shows it, what you expected, and what happened.

## Send a pull request

1. For a new language feature, open an issue first so we can agree on the syntax.
2. Add a test that fails without your change.
3. Run what CI runs:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```

4. Say what changed and why.

Two rules keep the language simple: plain Rust must pass through unchanged, and a mistake in a class should give an error from `rsharp`, not a confusing one from rustc.

Be kind. By contributing, you agree that your work is under the [MIT license](LICENSE).
