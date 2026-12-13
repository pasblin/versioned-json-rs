//! A command-line front end for a [`Registry`]: `upgrade`, the Rust counterpart of the
//! `versioned-json upgrade` command of the TypeScript library.
//!
//! A Rust program cannot load a registry at runtime, so there is no generic `versioned-json`
//! binary: build your own binary that owns the registry and hands it to [`run`]. See the
//! `upgrade` example (`cargo run --example upgrade --features cli -- --help`).
//!
//! ```text
//! Usage: <your-binary> [options] <input>
//!
//!   <input>             Path to a JSON file, or '-' to read from stdin.
//!   --out <path>        Write the migrated document to this file (default: stdout).
//!   --pretty            Pretty-print JSON output (2-space indent).
//!   --quiet             Suppress warnings on stderr.
//!   --allow-failed      Exit 0 even when validation produces errors.
//!   -h, --help          Show this help text.
//! ```
//!
//! The migrated document goes to stdout (or `--out`); warnings, errors and a one-line summary of
//! the run go to stderr:
//!
//! ```text
//! warn [DEPRECATED_FIELD] title: Field "title" is deprecated since version 2.
//! meta  detected=1 target=2 steps=1
//! ```
//!
//! # Exit codes
//!
//! The exit codes are a stable contract, so scripts can branch on them; see [`Exit`].
//!
//! # Differences from the TypeScript CLI
//!
//! - There is no `--registry` flag: the registry is the one you pass to [`run`].
//! - JSON numbers keep Rust's formatting (`1.0` stays `1.0`; JavaScript prints `1`).
//! - Arguments that are not valid UTF-8 are misuse.
//!
//! This module is available with the `cli` feature, which also enables `preserve_order` so the
//! output keeps the key order of the input document.

mod args;
mod report;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use serde_json::Value;

use crate::{Registry, Version};
use args::{Command, Options, USAGE};

/// How a run ended. The numeric codes are a stable contract.
///
/// | Variant | Code | Meaning |
/// |---|---|---|
/// | [`Exit::Success`] | 0 | The document was migrated, or `--allow-failed` was given |
/// | [`Exit::DocumentFailed`] | 1 | The document failed validation or migration |
/// | [`Exit::Misuse`] | 2 | Bad arguments, unreadable input, invalid JSON or an unwritable output |
///
/// # Examples
///
/// ```
/// use std::process::ExitCode;
/// use versioned_json::cli::Exit;
///
/// assert_eq!(Exit::DocumentFailed.code(), 1);
/// let _code: ExitCode = Exit::Misuse.into();
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Exit code 0: success, or a failed document with `--allow-failed`.
    Success,
    /// Exit code 1: the document failed validation or migration.
    DocumentFailed,
    /// Exit code 2: misuse (unknown flag, missing input, unreadable file, invalid JSON, an
    /// output that cannot be written).
    Misuse,
}

impl Exit {
    /// The process exit code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::DocumentFailed => 1,
            Self::Misuse => 2,
        }
    }
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit.code())
    }
}

/// Runs the `upgrade` command with the process stdin, stdout and stderr.
///
/// `args` are the command-line arguments **without** the program name, typically
/// `std::env::args_os().skip(1)`. See the [module documentation](self) for the flags and
/// [`Exit`] for the exit codes.
///
/// # Examples
///
/// ```no_run
/// use std::process::ExitCode;
/// use serde_json::Value;
/// use versioned_json::cli;
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Registry, Schema, Validation};
///
/// fn main() -> Result<ExitCode, versioned_json::RegistryError> {
///     let registry = Registry::builder()
///         .schema(Schema::new(1_u64, from_fn(|doc: &Value| Validation::valid(doc.clone()))))
///         .build()?;
///     Ok(cli::run(&registry, std::env::args_os().skip(1)))
/// }
/// ```
#[must_use = "return the exit code from `main` so the process reports the outcome"]
pub fn run<V, I, A>(registry: &Registry<V>, args: I) -> ExitCode
where
    V: Version,
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    run_with_io(
        registry,
        args,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
    .into()
}

/// Runs the `upgrade` command on the given streams: [`run`] without the process streams, so it
/// can be tested with in-memory buffers.
///
/// `stdin` is only read when the input is `-`. Problems are reported on `stderr` and returned as
/// an [`Exit`]; stderr write failures are ignored, as there is nowhere left to report them.
///
/// # Examples
///
/// ```
/// use serde_json::{Value, json};
/// use versioned_json::cli::{Exit, run_with_io};
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Migration, Registry, Schema, Validation};
///
/// let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));
/// let registry = Registry::builder()
///     .schema(Schema::new(1_u64, accept()))
///     .schema(Schema::new(2, accept()))
///     .migration(Migration::new(1, 2, |mut doc: Value| {
///         doc["version"] = json!(2);
///         Ok(doc)
///     }))
///     .build()?;
///
/// let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
/// let exit = run_with_io(
///     &registry,
///     ["-"],
///     &mut r#"{"version":1}"#.as_bytes(),
///     &mut stdout,
///     &mut stderr,
/// );
///
/// assert_eq!(exit, Exit::Success);
/// assert_eq!(String::from_utf8(stdout)?, "{\"version\":2}\n");
/// assert_eq!(String::from_utf8(stderr)?, "meta  detected=1 target=2 steps=1\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn run_with_io<V, I, A>(
    registry: &Registry<V>,
    args: I,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Exit
where
    V: Version,
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    match args::parse(args.into_iter().map(Into::into)) {
        Ok(Command::Help) => match write_stdout(stdout, stderr, &format!("{USAGE}\n")) {
            Ok(()) => Exit::Success,
            Err(exit) => exit,
        },
        Ok(Command::Upgrade(options)) => upgrade(registry, &options, stdin, stdout, stderr),
        Err(error) => {
            emit(stderr, &format!("{error}\n\n{USAGE}\n"));
            Exit::Misuse
        }
    }
}

/// Reads, processes and writes one document.
fn upgrade<V: Version>(
    registry: &Registry<V>,
    options: &Options,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Exit {
    let document = match read_document(&options.input, stdin) {
        Ok(document) => document,
        Err(message) => {
            emit(stderr, &format!("{message}\n"));
            return Exit::Misuse;
        }
    };

    match registry.process(document) {
        Ok(processed) => {
            if !options.quiet {
                emit_issues(stderr, "warn", &processed.warnings);
            }
            if let Err(exit) = write_document(options, &processed.data, stdout, stderr) {
                return exit;
            }
            if !options.quiet {
                emit(stderr, &report::meta_line(&processed.meta));
            }
            Exit::Success
        }
        Err(failure) => {
            if !options.quiet {
                emit_issues(stderr, "warn", &failure.warnings);
            }
            emit_issues(stderr, "error", &failure.errors);
            if !options.quiet {
                if let Some(line) = report::partial_meta_line(&failure.meta) {
                    emit(stderr, &line);
                }
            }
            if options.allow_failed {
                Exit::Success
            } else {
                Exit::DocumentFailed
            }
        }
    }
}

/// Reads the input (a file, or stdin for `-`) and parses it as JSON.
fn read_document(input: &str, stdin: &mut impl Read) -> Result<Value, String> {
    let mut bytes = Vec::new();
    let read = if input == "-" {
        stdin.read_to_end(&mut bytes).map(|_| ())
    } else {
        std::fs::read(input).map(|contents| bytes = contents)
    };
    read.map_err(|error| format!("Failed to read input \"{input}\": {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("Input is not valid JSON: {error}"))
}

/// Writes the migrated document to `--out`, or to stdout.
fn write_document(
    options: &Options,
    data: &Value,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<(), Exit> {
    let rendered = if options.pretty {
        serde_json::to_string_pretty(data)
    } else {
        serde_json::to_string(data)
    };
    let mut rendered = rendered.map_err(|error| {
        emit(stderr, &format!("Failed to serialize output: {error}\n"));
        Exit::Misuse
    })?;
    rendered.push('\n');

    match &options.out {
        Some(path) => std::fs::write(path, rendered).map_err(|error| {
            emit(
                stderr,
                &format!("Failed to write output \"{path}\": {error}\n"),
            );
            Exit::Misuse
        }),
        None => write_stdout(stdout, stderr, &rendered),
    }
}

/// Writes to stdout and flushes; a failure is reported on stderr as misuse.
fn write_stdout(stdout: &mut impl Write, stderr: &mut impl Write, text: &str) -> Result<(), Exit> {
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|error| {
            emit(
                stderr,
                &format!("Failed to write output to stdout: {error}\n"),
            );
            Exit::Misuse
        })
}

fn emit_issues(stderr: &mut impl Write, prefix: &str, issues: &[crate::Issue]) {
    for issue in issues {
        emit(stderr, &report::issue_line(prefix, issue));
    }
}

/// Best-effort write to stderr: if stderr is gone there is nowhere to report the failure.
fn emit(stderr: &mut impl Write, text: &str) {
    let _ = stderr.write_all(text.as_bytes());
}
