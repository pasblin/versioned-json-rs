//! A command-line upgrader for a small versioned document, built on `versioned_json::cli`.
//!
//! A Rust program cannot load a registry at runtime, so every binary links its own registry and
//! hands it to [`cli::run`]. This example registers three versions of a "settings" document:
//!
//! - version 1: `{ "version": 1, "theme": "dark" }`
//! - version 2: `theme` becomes `appearance.theme` (a migration), and `{ "version": 2, ... }`
//! - version 3: adds `appearance.density` and deprecates `legacyTheme` for removal in version 4
//!
//! Try it:
//!
//! ```text
//! cargo run --example upgrade --features cli -- --help
//! echo '{"version":1,"theme":"dark"}' | cargo run --example upgrade --features cli -- - --pretty
//! ```
//!
//! The exit code is `0` on success, `1` when the document fails, and `2` on misuse.

use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use versioned_json::deprecation::DeprecatedField;
use versioned_json::validation::{SerdeValidator, from_fn};
use versioned_json::{Migration, Registry, Schema, Validation, cli};

/// The shape of a version 3 document.
#[derive(Debug, Serialize, Deserialize)]
struct SettingsV3 {
    version: u64,
    appearance: Appearance,
    #[serde(
        default,
        rename = "legacyTheme",
        skip_serializing_if = "Option::is_none"
    )]
    legacy_theme: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Appearance {
    theme: String,
    #[serde(default = "default_density")]
    density: String,
}

fn default_density() -> String {
    "comfortable".to_owned()
}

/// Builds the registry: three schemas, two migrations and one deprecation.
fn registry() -> Result<Registry<u64>, Box<dyn std::error::Error>> {
    let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));

    Ok(Registry::builder()
        .schema(Schema::new(1_u64, accept()))
        .schema(Schema::new(2, accept()))
        .schema(
            Schema::new(3, SerdeValidator::<SettingsV3>::new())
                .deprecate(DeprecatedField::new("legacyTheme", 3)?.with_planned_removal(4)),
        )
        .migration(Migration::new(1, 2, |mut doc: Value| {
            let object = doc.as_object_mut().ok_or("the document is not an object")?;
            let theme = object.remove("theme").unwrap_or(Value::Null);
            object.insert("version".to_owned(), json!(2));
            object.insert("appearance".to_owned(), json!({ "theme": theme }));
            Ok(doc)
        }))
        .migration(Migration::new(2, 3, |mut doc: Value| {
            let object = doc.as_object_mut().ok_or("the document is not an object")?;
            object.insert("version".to_owned(), json!(3));
            Ok(doc)
        }))
        .build()?)
}

fn main() -> ExitCode {
    match registry() {
        Ok(registry) => cli::run(&registry, std::env::args_os().skip(1)),
        Err(error) => {
            eprintln!("invalid registry: {error}");
            ExitCode::from(cli::Exit::Misuse.code())
        }
    }
}
