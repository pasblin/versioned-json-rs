//! Tests of the `cli` feature, ported from the TypeScript `upgrade` command suite.
//!
//! The command is driven through [`run_with_io`] with in-memory streams. Cases of the TypeScript
//! suite that only exist because a JS module is loaded at runtime (`--registry`, `pickRegistry`)
//! have no counterpart: a Rust binary links its registry, and `--registry` is an unknown flag.
#![cfg(feature = "cli")]
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test helpers may panic: a panic is a failed test"
)]

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use versioned_json::cli::{Exit, run_with_io};
use versioned_json::deprecation::DeprecatedField;
use versioned_json::validation::from_fn;
use versioned_json::{Issue, Migration, Registry, Schema, Validation};

/// Version 1 accepts anything; version 2 requires a string `title`, and deprecates it.
fn registry() -> Registry<u64> {
    Registry::builder()
        .schema(
            Schema::new(1_u64, from_fn(|doc: &Value| Validation::valid(doc.clone())))
                .deprecate(DeprecatedField::new("legacy", 1).expect("valid path")),
        )
        .schema(
            Schema::new(
                2,
                from_fn(|doc: &Value| {
                    if doc.get("title").is_some_and(Value::is_string) {
                        Validation::valid(doc.clone())
                    } else {
                        Validation::invalid(vec![
                            Issue::error("BAD_TITLE", "title required").with_path("title"),
                        ])
                    }
                }),
            )
            .deprecate(DeprecatedField::new("title", 2).expect("valid path")),
        )
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            doc["tags"] = json!([]);
            Ok(doc)
        }))
        .build()
        .expect("valid registry")
}

/// Everything a run produced.
struct Outcome {
    exit: Exit,
    stdout: String,
    stderr: String,
}

fn run_args<I, A>(args: I, stdin: &str) -> Outcome
where
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let exit = run_with_io(
        &registry(),
        args,
        &mut stdin.as_bytes(),
        &mut stdout,
        &mut stderr,
    );
    Outcome {
        exit,
        stdout: String::from_utf8(stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8(stderr).expect("stderr is UTF-8"),
    }
}

fn run_cli(args: &[&str], stdin: &str) -> Outcome {
    run_args(args.iter().copied(), stdin)
}

/// A unique scratch directory, removed on drop even when the test fails.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "versioned-json-cli-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create scratch dir");
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, contents: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, contents).expect("write scratch file");
        path_str(&path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn path_str(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}

const DOC_V1: &str = r#"{"version":1,"title":"hello"}"#;

// ---- happy path ------------------------------------------------------------------------------

#[test]
fn migrates_a_v1_file_and_writes_compact_json_to_stdout() {
    let dir = ScratchDir::new();
    let input = dir.write("doc.json", DOC_V1);

    let out = run_cli(&[&input], "");

    assert_eq!(out.exit, Exit::Success);
    assert_eq!(
        out.stdout,
        "{\"version\":2,\"title\":\"hello\",\"tags\":[]}\n"
    );
    assert!(
        out.stderr.contains("warn [DEPRECATED_FIELD] title:"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("meta  detected=1 target=2 steps=1\n"),
        "{}",
        out.stderr
    );
}

#[test]
fn writes_to_out_and_pretty_prints_when_asked() {
    let dir = ScratchDir::new();
    let input = dir.write("doc.json", DOC_V1);
    let target = dir.path("out.json");

    let out = run_cli(&["--out", &path_str(&target), "--pretty", &input], "");

    assert_eq!(out.exit, Exit::Success);
    assert_eq!(out.stdout, "");
    let written = std::fs::read_to_string(&target).expect("output file");
    assert_eq!(
        written,
        "{\n  \"version\": 2,\n  \"title\": \"hello\",\n  \"tags\": []\n}\n"
    );
}

#[test]
fn accepts_the_equals_form_of_out() {
    let dir = ScratchDir::new();
    let input = dir.write("doc.json", DOC_V1);
    let target = dir.path("out.json");

    let out = run_cli(&[&format!("--out={}", path_str(&target)), &input], "");

    assert_eq!(out.exit, Exit::Success);
    assert!(
        std::fs::read_to_string(&target)
            .expect("output file")
            .ends_with("}\n")
    );
}

#[test]
fn reads_stdin_when_the_input_is_a_dash() {
    let out = run_cli(&["-"], r#"{"version":1,"title":"piped"}"#);

    assert_eq!(out.exit, Exit::Success);
    let printed: Value = serde_json::from_str(&out.stdout).expect("JSON on stdout");
    assert_eq!(printed["title"], "piped");
}

#[test]
fn double_dash_ends_the_options() {
    let out = run_cli(&["--quiet", "--", "-"], DOC_V1);

    assert_eq!(out.exit, Exit::Success);
    assert!(out.stdout.contains("\"tags\""));
}

#[test]
fn quiet_suppresses_warnings_and_meta_on_success() {
    let out = run_cli(&["--quiet", "-"], DOC_V1);

    assert_eq!(out.exit, Exit::Success);
    assert_eq!(out.stderr, "");
    assert!(!out.stdout.is_empty());
}

#[test]
fn a_document_already_at_the_latest_version_is_not_migrated() {
    let out = run_cli(&["-"], r#"{"version":2,"title":"x"}"#);

    assert_eq!(out.exit, Exit::Success);
    assert!(
        out.stderr.contains("meta  detected=2 target=2 steps=0\n"),
        "{}",
        out.stderr
    );
}

// ---- help and argument errors ----------------------------------------------------------------

#[test]
fn help_prints_usage_to_stdout_and_succeeds() {
    for flag in ["--help", "-h"] {
        let out = run_cli(&[flag], "");
        assert_eq!(out.exit, Exit::Success);
        assert!(
            out.stdout
                .starts_with("Usage: <your-binary> [options] <input>"),
            "{}",
            out.stdout
        );
        assert!(out.stdout.contains("Exit codes:"));
        assert_eq!(out.stderr, "");
    }
}

#[test]
fn missing_input_is_misuse_and_prints_usage() {
    let out = run_cli(&[], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert_eq!(out.stdout, "");
    assert!(
        out.stderr.starts_with("Missing required <input> argument"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("Usage: <your-binary>"));
}

#[test]
fn extra_positionals_are_misuse() {
    let out = run_cli(&["a.json", "b.json", "c.json"], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr
            .starts_with("Too many positional arguments: \"b.json\", \"c.json\"."),
        "{}",
        out.stderr
    );
}

#[test]
fn unknown_flags_are_misuse() {
    for flag in ["--bogus", "--registry", "-x"] {
        let out = run_cli(&[flag, "doc.json"], "");
        assert_eq!(out.exit, Exit::Misuse, "{flag}");
        assert!(
            out.stderr.starts_with(&format!("Unknown option '{flag}'")),
            "{}",
            out.stderr
        );
    }
}

#[test]
fn unknown_flags_win_over_help() {
    let out = run_cli(&["--bogus", "--help"], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert_eq!(out.stdout, "");
}

#[test]
fn out_needs_a_value() {
    let missing = run_cli(&["doc.json", "--out"], "");
    assert_eq!(missing.exit, Exit::Misuse);
    assert!(
        missing
            .stderr
            .starts_with("Option '--out <path>' argument missing"),
        "{}",
        missing.stderr
    );

    let ambiguous = run_cli(&["--out", "--pretty", "doc.json"], "");
    assert_eq!(ambiguous.exit, Exit::Misuse);
    assert!(
        ambiguous
            .stderr
            .starts_with("Option '--out <path>' argument is ambiguous"),
        "{}",
        ambiguous.stderr
    );
}

#[test]
fn flags_do_not_take_values() {
    let out = run_cli(&["--pretty=yes", "doc.json"], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr
            .starts_with("Option '--pretty' does not take an argument"),
        "{}",
        out.stderr
    );
}

#[cfg(unix)]
#[test]
fn arguments_that_are_not_utf8_are_misuse() {
    use std::os::unix::ffi::OsStringExt;

    let bad = OsString::from_vec(vec![b'a', 0xFF, b'.', b'j']);
    let out = run_args([bad], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr.starts_with("Arguments must be valid UTF-8"),
        "{}",
        out.stderr
    );
}

// ---- input and output failures ---------------------------------------------------------------

#[test]
fn a_missing_input_file_is_misuse() {
    let dir = ScratchDir::new();
    let missing = path_str(&dir.path("nope.json"));

    let out = run_cli(&[&missing], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr
            .starts_with(&format!("Failed to read input \"{missing}\":")),
        "{}",
        out.stderr
    );
}

#[test]
fn invalid_json_is_misuse() {
    let dir = ScratchDir::new();
    let input = dir.write("doc.json", "not-json");

    let out = run_cli(&[&input], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr.starts_with("Input is not valid JSON:"),
        "{}",
        out.stderr
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn invalid_json_on_stdin_is_misuse() {
    let out = run_cli(&["-"], "{");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr.starts_with("Input is not valid JSON:"),
        "{}",
        out.stderr
    );
}

#[test]
fn an_unwritable_out_path_is_misuse() {
    let dir = ScratchDir::new();
    let input = dir.write("doc.json", DOC_V1);
    let target = path_str(&dir.path("no-such-dir").join("out.json"));

    let out = run_cli(&["--out", &target, &input], "");

    assert_eq!(out.exit, Exit::Misuse);
    assert!(
        out.stderr
            .contains(&format!("Failed to write output \"{target}\":")),
        "{}",
        out.stderr
    );
}

struct FailingReader;

impl Read for FailingReader {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("stdin closed"))
    }
}

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_unreadable_stdin_is_misuse() {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();

    let exit = run_with_io(
        &registry(),
        ["-"],
        &mut FailingReader,
        &mut stdout,
        &mut stderr,
    );

    assert_eq!(exit, Exit::Misuse);
    let stderr = String::from_utf8(stderr).expect("UTF-8");
    assert!(
        stderr.starts_with("Failed to read input \"-\": stdin closed"),
        "{stderr}"
    );
}

#[test]
fn an_unwritable_stdout_is_misuse() {
    let mut stderr = Vec::new();

    let exit = run_with_io(
        &registry(),
        ["--quiet", "-"],
        &mut DOC_V1.as_bytes(),
        &mut FailingWriter,
        &mut stderr,
    );

    assert_eq!(exit, Exit::Misuse);
    let stderr = String::from_utf8(stderr).expect("UTF-8");
    assert!(
        stderr.starts_with("Failed to write output to stdout:"),
        "{stderr}"
    );
}

// ---- document failures -----------------------------------------------------------------------

#[test]
fn a_failing_document_exits_1_and_prints_errors_and_meta() {
    let out = run_cli(&["-"], r#"{"version":2}"#);

    assert_eq!(out.exit, Exit::DocumentFailed);
    assert_eq!(out.stdout, "");
    assert!(
        out.stderr
            .contains("error [BAD_TITLE] title: title required\n"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("meta  detected=2 target=2"),
        "{}",
        out.stderr
    );
}

#[test]
fn issues_about_the_whole_document_show_the_root_marker() {
    let out = run_cli(&["-"], "{}");

    assert_eq!(out.exit, Exit::DocumentFailed);
    assert!(
        out.stderr.contains("error [MISSING_VERSION] <root>: "),
        "{}",
        out.stderr
    );
}

#[test]
fn allow_failed_exits_0_but_still_reports_and_writes_nothing() {
    let out = run_cli(&["--allow-failed", "-"], r#"{"version":2}"#);

    assert_eq!(out.exit, Exit::Success);
    assert_eq!(out.stdout, "");
    assert!(out.stderr.contains("error [BAD_TITLE]"), "{}", out.stderr);
}

#[test]
fn quiet_keeps_the_errors_but_drops_the_meta_summary_on_failure() {
    let out = run_cli(&["--quiet", "-"], r#"{"version":2}"#);

    assert_eq!(out.exit, Exit::DocumentFailed);
    assert!(out.stderr.contains("error [BAD_TITLE]"), "{}", out.stderr);
    assert!(!out.stderr.contains("meta"), "{}", out.stderr);
}

#[test]
fn warnings_precede_errors_and_quiet_drops_only_the_warnings() {
    // The migrated title is not a string, so the run fails after warning about `legacy`.
    let doc = r#"{"version":1,"title":5,"legacy":true}"#;
    let loud = run_cli(&["-"], doc);
    let quiet = run_cli(&["--quiet", "-"], doc);

    assert_eq!(loud.exit, Exit::DocumentFailed);
    assert_eq!(quiet.exit, Exit::DocumentFailed);
    let warn = loud
        .stderr
        .find("warn [DEPRECATED_FIELD] legacy:")
        .expect("warning shown");
    let error = loud.stderr.find("error [").expect("error shown");
    assert!(warn < error, "{}", loud.stderr);
    assert!(!quiet.stderr.contains("warn "), "{}", quiet.stderr);
    assert!(quiet.stderr.contains("error ["), "{}", quiet.stderr);
}

// ---- exit codes ------------------------------------------------------------------------------

#[test]
fn exit_codes_are_a_stable_contract() {
    assert_eq!(Exit::Success.code(), 0);
    assert_eq!(Exit::DocumentFailed.code(), 1);
    assert_eq!(Exit::Misuse.code(), 2);
    let _success: std::process::ExitCode = Exit::Success.into();
}

#[test]
fn run_uses_the_process_streams() {
    let code = versioned_json::cli::run(&registry(), ["--help"]);

    assert_eq!(
        format!("{code:?}"),
        format!("{:?}", std::process::ExitCode::SUCCESS)
    );
}
