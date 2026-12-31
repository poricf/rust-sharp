mod json;
mod report;

use report::Report;
use rust_sharp::Translation;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const HELP: &str = "\
rsharp: the Rust Sharp compiler

Usage:
  rsharp run FILE [ARGS...]      compile and run a program
  rsharp build FILE [-o OUTPUT]  compile a program
  rsharp emit FILE               print the Rust it becomes
  rsharp --version

Set RUSTC to use a different rustc.";

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> Result<ExitCode, String> {
    let words: Vec<_> = args
        .iter()
        .map(|a| a.to_str().unwrap_or_default())
        .collect();
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => println!("{HELP}"),
        ["--version" | "-V"] => println!("rsharp {}", env!("CARGO_PKG_VERSION")),
        ["emit", _] => print!("{}", translate(Path::new(&args[1]))?.1.rust()),
        ["build", _] => {
            let file = Path::new(&args[1]);
            let name = file.file_stem().unwrap_or_default();
            let output = PathBuf::from(name).with_extension(env::consts::EXE_EXTENSION);
            compile(file, &output)?;
        }
        ["build", _, "-o", _] => compile(Path::new(&args[1]), Path::new(&args[3]))?,
        ["run", _, ..] => return run_program(Path::new(&args[1]), &args[2..]),
        _ => return Err(format!("error: unknown command\n\n{HELP}")),
    }
    Ok(ExitCode::SUCCESS)
}

/// The source of a file and its translation.
fn translate(file: &Path) -> Result<(String, Translation), String> {
    let shown = file.display();
    let src = fs::read_to_string(file).map_err(|e| format!("error: {shown}: {e}"))?;
    let translation = rust_sharp::translate(&src).map_err(|e| format!("error: {shown}:{e}"))?;
    Ok((src, translation))
}

fn compile(file: &Path, output: &Path) -> Result<(), String> {
    let (src, translation) = translate(file)?;
    let dir = TempDir::new()?;
    let main = dir.0.join("main.rs");
    fs::write(&main, translation.rust()).map_err(|e| format!("error: {}: {e}", main.display()))?;
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let result = Command::new(&rustc)
        .args(["--edition", "2021", "--error-format=json", "-o"])
        .arg(output)
        .arg(&main)
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|child| child.wait_with_output())
        .map_err(|e| format!("error: could not run {}: {e}", rustc.to_string_lossy()))?;

    let shown = file.display().to_string();
    let generated = main.display().to_string();
    let no_color = env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let color = std::io::stderr().is_terminal() && !no_color;
    let mut report = Report::new(&shown, &src, &translation, &generated, color);
    for line in String::from_utf8_lossy(&result.stderr).lines() {
        eprint!("{}", report.line(line));
    }
    if result.status.success() {
        return Ok(());
    }
    Err(report.summary())
}

fn run_program(file: &Path, args: &[OsString]) -> Result<ExitCode, String> {
    let dir = TempDir::new()?;
    let program = dir
        .0
        .join("program")
        .with_extension(env::consts::EXE_EXTENSION);
    compile(file, &program)?;
    let status = Command::new(&program)
        .args(args)
        .status()
        .map_err(|e| format!("error: could not run the program: {e}"))?;
    let code = status
        .code()
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(1);
    Ok(ExitCode::from(code))
}

/// A new directory, removed again on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!("rsharp-{}-{}", std::process::id(), now.as_nanos());
        let path = env::temp_dir().join(name);
        // Fails if the path exists, so nobody else can own it.
        fs::create_dir(&path).map_err(|e| format!("error: {}: {e}", path.display()))?;
        Ok(TempDir(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
