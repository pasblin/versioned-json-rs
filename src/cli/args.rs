//! Command-line argument parsing, strict like Node's `util.parseArgs` used by the TypeScript CLI.

use std::ffi::OsString;

/// The usage text printed by `--help` and after a misuse error.
pub(super) const USAGE: &str = "\
Usage: <your-binary> [options] <input>

Migrate a JSON document up to the latest version declared by the registry built into this
binary.

Arguments:
  <input>             Path to a JSON file, or '-' to read from stdin.

Options:
  --out <path>        Write the migrated document to this file. When omitted
                      the document is written to stdout.
  --pretty            Pretty-print JSON output (2-space indent).
  --quiet             Suppress warnings on stderr.
  --allow-failed      Exit 0 even when validation produces errors.
  -h, --help          Show this help text.

Exit codes:
  0  success (or --allow-failed)
  1  the document failed validation or migration
  2  misuse (bad CLI args, unreadable input, invalid JSON, etc.)";

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Command {
    /// Print the usage text.
    Help,
    /// Upgrade one document.
    Upgrade(Options),
}

/// The options of an upgrade run.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Options {
    /// Path of the input file, or `-` for stdin.
    pub(super) input: String,
    /// Path of the output file; stdout when absent.
    pub(super) out: Option<String>,
    /// Indent the output with two spaces.
    pub(super) pretty: bool,
    /// Suppress warnings and the meta summary.
    pub(super) quiet: bool,
    /// Succeed even when the document fails.
    pub(super) allow_failed: bool,
}

/// Invalid arguments; the message is meant for stderr.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub(super) struct UsageError(String);

/// Parses the arguments (without the program name).
///
/// Like the TypeScript CLI, parse errors win over `--help`, and `--help` wins over the checks on
/// the positional arguments.
pub(super) fn parse<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter().map(into_utf8);
    let mut help = false;
    let mut options = Options {
        input: String::new(),
        out: None,
        pretty: false,
        quiet: false,
        allow_failed: false,
    };
    let mut positionals = Vec::new();
    let mut only_positionals = false;

    while let Some(arg) = args.next() {
        let arg = arg?;
        if only_positionals || arg == "-" || !arg.starts_with('-') {
            positionals.push(arg);
        } else if arg == "--" {
            only_positionals = true;
        } else if arg == "-h" {
            help = true;
        } else if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            match name {
                "help" => help |= switch(name, inline)?,
                "pretty" => options.pretty |= switch(name, inline)?,
                "quiet" => options.quiet |= switch(name, inline)?,
                "allow-failed" => options.allow_failed |= switch(name, inline)?,
                "out" => {
                    let value = match inline {
                        Some(value) => value.to_owned(),
                        None => take_value(name, args.next().transpose()?)?,
                    };
                    options.out = Some(value);
                }
                _ => return Err(unknown(&arg)),
            }
        } else {
            return Err(unknown(&arg));
        }
    }

    if help {
        return Ok(Command::Help);
    }
    let mut positionals = positionals.into_iter();
    let Some(input) = positionals.next() else {
        return Err(UsageError(
            "Missing required <input> argument (use \"-\" for stdin).".to_owned(),
        ));
    };
    let extra: Vec<String> = positionals
        .map(|arg| serde_json::Value::String(arg).to_string())
        .collect();
    if !extra.is_empty() {
        return Err(UsageError(format!(
            "Too many positional arguments: {}.",
            extra.join(", ")
        )));
    }
    options.input = input;
    Ok(Command::Upgrade(options))
}

fn into_utf8(arg: OsString) -> Result<String, UsageError> {
    arg.into_string().map_err(|arg| {
        UsageError(format!(
            "Arguments must be valid UTF-8: {}.",
            arg.to_string_lossy()
        ))
    })
}

fn unknown(arg: &str) -> UsageError {
    UsageError(format!("Unknown option '{arg}'."))
}

/// A boolean flag: `--name` is on; `--name=value` is an error.
fn switch(name: &str, inline: Option<&str>) -> Result<bool, UsageError> {
    match inline {
        None => Ok(true),
        Some(_) => Err(UsageError(format!(
            "Option '--{name}' does not take an argument."
        ))),
    }
}

/// The value of `--name <path>`: the next argument, unless it is missing or looks like an option.
fn take_value(name: &str, next: Option<String>) -> Result<String, UsageError> {
    match next {
        None => Err(UsageError(format!(
            "Option '--{name} <path>' argument missing."
        ))),
        Some(value) if value.len() > 1 && value.starts_with('-') => Err(UsageError(format!(
            "Option '--{name} <path>' argument is ambiguous. To use a value that starts with a \
             dash, write '--{name}={value}'."
        ))),
        Some(value) => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, UsageError> {
        parse(args.iter().map(OsString::from))
    }

    fn message(args: &[&str]) -> String {
        parse_strs(args)
            .expect_err("the arguments are invalid")
            .to_string()
    }

    #[test]
    fn help_is_recognised_in_both_spellings() {
        assert_eq!(parse_strs(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["-h"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["doc.json", "-h"]), Ok(Command::Help));
    }

    #[test]
    fn the_input_is_required() {
        assert!(message(&[]).starts_with("Missing required <input>"));
        assert!(message(&["--quiet"]).starts_with("Missing required <input>"));
    }

    #[test]
    fn extra_positionals_are_listed() {
        assert_eq!(
            message(&["a.json", "b.json", "c d.json"]),
            "Too many positional arguments: \"b.json\", \"c d.json\"."
        );
    }

    #[test]
    fn unknown_options_are_rejected() {
        assert_eq!(
            message(&["--bogus", "doc.json"]),
            "Unknown option '--bogus'."
        );
        assert_eq!(message(&["-x", "doc.json"]), "Unknown option '-x'.");
        assert_eq!(
            message(&["--bogus=1", "doc.json"]),
            "Unknown option '--bogus=1'."
        );
    }

    #[test]
    fn parses_every_supported_option() {
        let parsed = parse_strs(&[
            "--out",
            "o.json",
            "--pretty",
            "--quiet",
            "--allow-failed",
            "doc.json",
        ]);

        assert_eq!(
            parsed,
            Ok(Command::Upgrade(Options {
                input: "doc.json".to_owned(),
                out: Some("o.json".to_owned()),
                pretty: true,
                quiet: true,
                allow_failed: true,
            }))
        );
    }

    #[test]
    fn a_lone_dash_is_the_input_and_a_valid_out_value() {
        let parsed = parse_strs(&["--out", "-", "-"]);

        let Ok(Command::Upgrade(options)) = parsed else {
            panic!("expected an upgrade, got {parsed:?}");
        };
        assert_eq!(options.out.as_deref(), Some("-"));
        assert_eq!(options.input, "-");
    }

    #[test]
    fn a_dash_prefixed_out_value_needs_the_equals_form() {
        assert!(message(&["--out", "-o.json", "doc.json"]).contains("--out=-o.json"));
        let parsed = parse_strs(&["--out=-o.json", "doc.json"]);
        let Ok(Command::Upgrade(options)) = parsed else {
            panic!("expected an upgrade, got {parsed:?}");
        };
        assert_eq!(options.out.as_deref(), Some("-o.json"));
    }

    #[test]
    fn double_dash_turns_the_rest_into_positionals() {
        let parsed = parse_strs(&["--", "--quiet"]);

        let Ok(Command::Upgrade(options)) = parsed else {
            panic!("expected an upgrade, got {parsed:?}");
        };
        assert_eq!(options.input, "--quiet");
        assert!(!options.quiet);
    }
}
