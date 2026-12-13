# versioned-json

[![CI](https://github.com/pasblin/versioned-json-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/pasblin/versioned-json-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![MSRV: 1.85](https://img.shields.io/badge/MSRV-1.85-blue.svg)](#minimum-supported-rust-version)

> Lifecycle toolkit for versioned JSON documents: version detection, forward migrations, field
> deprecations, version retirement and pluggable validators.

`versioned-json` is the Rust redesign of the TypeScript library
[`@pasblin/versioned-json`](https://github.com/pasblin/versioned-json). It reads a JSON document of
**any** supported version, migrates it to the **latest** one, and tells you what is wrong or
deprecated along the way, as data instead of panics.

Jump to: [Quick start](#quick-start) · [How `process` works](#how-process-works) ·
[Issues and codes](#issues-and-stable-codes) · [Validators](#validators) · [CLI](#command-line-upgrader) ·
[Differences from the TypeScript library](#differences-from-the-typescript-library) ·
[Comparison](#comparison-with-existing-crates)

## What problem does it solve?

Long-lived JSON documents change shape over time. Once a document is in production you cannot just
rename a field, drop a column or tighten a type without breaking every copy already stored
somewhere. `versioned-json` manages that lifecycle with a small, opinionated toolkit:

- **Per-version schemas**: describe what each historical version looked like.
- **Pure forward migrations**: `v(n) -> v(n+1)`, no skipping, enforced when the registry is built.
- **One result shape**: whatever the input version, a successful run returns the latest version.
- **Errors vs warnings**: problems are structured [`Issue`]s with stable codes and paths, not
  exceptions, so you can render them in a UI or a log.
- **Deprecations as data**: mark a field deprecated on any schema; the registry reports it with a
  precise path, even when a migration removes it before reaching the latest shape.
- **Retirement**: raise `min_supported_version` to soft-retire old versions before deleting their
  migrations.
- **Pluggable validators**: serde types, JSON Schema, `garde` rules, or your own closure.

[`Issue`]: https://docs.rs/versioned-json/latest/versioned_json/struct.Issue.html

## Project policy

This library enforces, or makes it easy to enforce, the following rules:

1. **Never remove fields directly**: deprecate them first.
2. **Never change the meaning of an existing field**: add a new one and deprecate the old.
3. **New fields always ship with an explicit default**, applied by a migration.
4. **Every new version requires a migration from the previous one**: a missing step is a
   `RegistryError` when the registry is built, not a surprise at runtime.
5. **The internal model is always the latest version**: callers never see intermediate shapes.
6. **Validators distinguish error from warning**: `Severity::Error` blocks the result,
   `Severity::Warning` does not.
7. **Tests include real fixtures of old versions**: see `tests/fixtures/` and `tests/conformance.rs`.

## Installation

```sh
cargo add versioned-json
```

The default build has no optional dependencies. Enable what you need:

| Feature        | Adds                                                                                     |
| -------------- | ---------------------------------------------------------------------------------------- |
| `semver`       | `Version` for `semver::Version`                                                          |
| `jsonschema`   | `JsonSchemaValidator`: JSON Schema validation, every error reported                      |
| `garde`        | `GardeValidator<T>`: serde structure check, then `garde` rules, every violation reported |
| `preserve_order` | Keeps JSON object keys in document order (`serde_json/preserve_order`)                 |
| `cli`          | The `cli` module, a command-line front end for your own binary (implies `preserve_order`) |

```sh
cargo add versioned-json --features semver,jsonschema
```

## Quick start

Describe each version, connect them with migrations, build the registry once, and process any
document:

```rust
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use versioned_json::validation::SerdeValidator;
use versioned_json::{DeprecatedField, Migration, Registry, Schema, codes};

// 1. One serde type per version describes what a valid document looks like.
#[derive(Serialize, Deserialize)]
struct NoteV1 {
    version: u64,
    title: String,
}

#[derive(Serialize, Deserialize)]
struct NoteV2 {
    version: u64,
    title: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct NoteV3 {
    version: u64,
    title: String,
    name: String,
    tags: Vec<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 2. Register the schemas, the migrations between them, and the deprecations.
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, SerdeValidator::<NoteV1>::new()))
        .schema(Schema::new(2, SerdeValidator::<NoteV2>::new()))
        .schema(
            Schema::new(3, SerdeValidator::<NoteV3>::new()).deprecate(
                DeprecatedField::new("title", 3)?
                    .with_planned_removal(5)
                    .with_replacement("name")
                    .with_reason("renamed"),
            ),
        )
        // New fields ship with an explicit default, applied by the migration.
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            doc["tags"] = json!([]);
            Ok(doc)
        }))
        .migration(Migration::new(2, 3, |mut doc: Value| {
            doc["version"] = json!(3);
            doc["name"] = doc["title"].clone();
            Ok(doc)
        }))
        .build()?; // checks the whole configuration once

    // 3. Process any document, whatever its version.
    let processed = registry.process(json!({ "version": 1, "title": "Hello" }))?;

    assert_eq!(
        processed.data,
        json!({ "version": 3, "title": "Hello", "name": "Hello", "tags": [] })
    );
    assert_eq!(processed.meta.detected_version, 1);
    assert_eq!(processed.meta.target_version, 3);
    assert_eq!(processed.meta.applied_migrations.len(), 2);
    assert_eq!(
        processed.warnings[0].message,
        "Field \"title\" is deprecated since version 3 and is scheduled for removal in version 5; \
         use \"name\" instead (renamed)."
    );

    // 4. Problems come back as data, never as a panic.
    let error = registry.process(json!({ "version": 9 })).unwrap_err();
    assert_eq!(error.errors[0].code, codes::FUTURE_VERSION);
    Ok(())
}
```

`Registry` is immutable and `Send + Sync`: build it once and share it. `process` takes the
document by value and returns either a [`Processed`] (the data, the warnings and the run metadata)
or a [`ProcessError`] (the blocking issues, the warnings collected so far and partial metadata).
`ProcessError` implements `std::error::Error`, so `?` works.

The migrations stamp the new `version` themselves. Nothing bumps it for you, so make the validator
of each version check it (a `version: u64` field is the minimum; a literal check is stricter).

[`Processed`]: https://docs.rs/versioned-json/latest/versioned_json/struct.Processed.html
[`ProcessError`]: https://docs.rs/versioned-json/latest/versioned_json/struct.ProcessError.html

## How `process` works

`Registry::process` runs the same pipeline every time:

| Step | What happens                                                                            | Failure code                                           |
| ---- | --------------------------------------------------------------------------------------- | ------------------------------------------------------ |
| 1    | Detect the version (`resolve_version`, else the version field, else `assume_version`) and gate it: newer than latest, retired, or not registered | `MISSING_VERSION`, `UNKNOWN_VERSION`, `FUTURE_VERSION`, `UNSUPPORTED_LEGACY_VERSION` |
| 2    | Report the deprecated fields of the source schema found in the **raw** input             | warnings `DEPRECATED_FIELD`, stage `source`            |
| 3    | Validate the input against its own schema (`strict_source`, on by default)              | validator codes, stage `source`                        |
| 4    | Run the migration chain up to the latest version, then call `on_migration` for each applied step | `MIGRATION_FAILED`                            |
| 5    | When migrations ran, check that the migrated output declares the latest version         | `MIGRATION_OUTPUT_INVALID`, stage `migrated`           |
| 6    | When migrations ran, report the deprecated fields of the latest schema found in the **raw** migrated output | warnings `DEPRECATED_FIELD`, stage `migrated` |
| 7    | Validate the result against the latest schema                                           | validator codes, stage `migrated`, after `MIGRATION_OUTPUT_INVALID` |

Details worth knowing:

- A document that is already at the latest version is validated **once**, so a validator warning
  is not reported twice, and only the source walk of step 2 reports its deprecated fields.
- Deprecated fields are looked up in data no validator has touched, so a default that a validator
  fills in never raises a deprecation warning. The latest walk skips the paths the source walk
  already reported, so a field deprecated in both schemas is reported once.
- Deprecation warnings never block. A document can be deprecated *and* invalid, and the error
  keeps every warning produced before the failure. Warnings come back in the order they were
  produced: source deprecations, source validator warnings, latest deprecations, latest validator
  warnings.
- The registry is checked when it is built (`Registry::builder()...build()`): duplicate schemas or
  migrations, a missing schema for `latest`, `min_supported_version`, `assume_version` or either
  end of a migration, a migration that does not move forward, or a gap in the chain are a
  [`RegistryError`], never a runtime surprise.

[`RegistryError`]: https://docs.rs/versioned-json/latest/versioned_json/enum.RegistryError.html

### Migration output must satisfy the latest schema

After the chain runs, the result is validated against the **latest** schema. A later schema can
therefore never demand more than the earlier data provides unless a migration supplies it. When it
does not, the error list starts with a synthetic `MIGRATION_OUTPUT_INVALID` issue, and every
validator issue carries a [`Stage`], so you can tell "the input is wrong" from "a migration
under-delivered":

```rust
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use versioned_json::validation::SerdeValidator;
use versioned_json::{Migration, Registry, Schema, Stage, codes};

#[derive(Serialize, Deserialize)]
struct DocV1 {
    version: u64,
    title: String,
}

#[derive(Serialize, Deserialize)]
struct DocV2 {
    version: u64,
    title: String,
    id: u64, // v2 tightens the contract: `id` is required
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, SerdeValidator::<DocV1>::new()))
        .schema(Schema::new(2, SerdeValidator::<DocV2>::new()))
        // BROKEN: forgets to materialize `id`.
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            Ok(doc)
        }))
        .build()?;

    let error = registry.process(json!({ "version": 1, "title": "x" })).unwrap_err();

    assert_eq!(error.errors[0].code, codes::MIGRATION_OUTPUT_INVALID);
    assert_eq!(error.errors[1].code, "SERDE_INVALID");
    assert_eq!(error.errors[1].stage, Some(Stage::Migrated)); // fix the migration, not the input
    Ok(())
}
```

Tightening a schema between versions is migration work, not schema work (project policy 3).

Two more checks keep the blame where it belongs:

- **Migrations stamp the version.** The pipeline never bumps the version for you. After the chain,
  the migrated output must declare the latest version where the input's version was read
  (`resolve_version`, else the version field; `assume_version` never applies here). Otherwise the
  only error is `MIGRATION_OUTPUT_INVALID` with `meta` `{ "expected": <latest>, "actual": <value
  or null> }`, and latest validation does not run.
- **A lenient run can still blame the input.** With `strict_source(false)` the input is not
  validated up front. When the migrated output then fails, the raw input is validated against its
  source schema: if it fails too, you get those `source`-stage errors (the input was bad) instead
  of `MIGRATION_OUTPUT_INVALID`.

[`Stage`]: https://docs.rs/versioned-json/latest/versioned_json/enum.Stage.html

## Issues and stable codes

Everything the pipeline reports is an [`Issue`]: `severity`, `code`, `message`, `path`, and optional
`meta` and `stage`. Issues serialize to the same JSON shape as the TypeScript library. **Codes are
a public contract**: once published, a code never changes meaning, and new codes may appear in
minor releases (the enums and structs are `#[non_exhaustive]`). The constants live in
`versioned_json::codes`.

| Code                         | Reported as                  | Meaning                                                              |
| ---------------------------- | ---------------------------- | -------------------------------------------------------------------- |
| `MISSING_VERSION`            | error in `ProcessError`      | No version found and no `assume_version` configured                  |
| `UNKNOWN_VERSION`            | error in `ProcessError`      | The version value is not valid, or is not registered                 |
| `FUTURE_VERSION`             | error in `ProcessError`      | The version is newer than the latest one                             |
| `UNSUPPORTED_LEGACY_VERSION` | error in `ProcessError`      | The version is older than `min_supported_version` (retired)          |
| `MIGRATION_FAILED`           | error in `ProcessError`      | A migration step returned an error; `meta.cause` carries its message (cut at 10,000 characters) |
| `MIGRATION_OUTPUT_INVALID`   | error in `ProcessError`      | The migrated document failed the latest schema; always first         |
| `VALIDATION_FAILED`          | `ProcessError::code()`, issue | Umbrella code of a failed run; also a validator that rejected without issues, and a `process_into` type mismatch |
| `DEPRECATED_FIELD`           | warning                      | A deprecated field is present                                        |
| `MIGRATION_GAP`              | `RegistryError::code()`      | The migrations do not form a contiguous chain                        |
| `INVALID_REGISTRY`           | `RegistryError::code()`      | Any other configuration mistake found by `build()`                   |
| `SERDE_INVALID`              | validator issue              | `SerdeValidator` failure (and the structural step of `GardeValidator`) |
| `JSONSCHEMA_<keyword>`       | validator issue              | `JsonSchemaValidator` failure, such as `JSONSCHEMA_required`         |
| `JSONSCHEMA_INVALID`         | validator issue              | JSON Schema failure whose keyword is not known                       |
| `GARDE_INVALID`              | validator issue              | `GardeValidator` rule violation                                      |

`path` uses one format everywhere: `items[0].sub.flag`, and an empty string for the whole
document. Your own validators can report any code they like.

## Version types

A version is any type that implements [`Version`]: `Ord + Clone + Debug + Display + Send + Sync +
'static`, plus a conversion from and to JSON. The ordering comes from `Ord`, so the greater
version is the newer one.

| Type                | JSON form                                      | Notes                                        |
| ------------------- | ---------------------------------------------- | -------------------------------------------- |
| `u64` and the other integer types | non-negative integer (`4` and `4.0` both read as `4`) | The default choice; `u64` recommended |
| `String`            | non-empty string                               | Ordered lexicographically by bytes           |
| `semver::Version`   | string such as `"1.2.3"`                       | Feature `semver`                             |
| Your own type       | whatever you decide                            | Implement `Version`                          |

A custom version scheme, such as `year.minor` releases, needs three things:

```rust
use std::fmt;

use serde_json::{Value, json};
use versioned_json::Version;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Release {
    year: u16,
    minor: u16,
}

impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.year, self.minor)
    }
}

impl Version for Release {
    fn from_json(value: &Value) -> Option<Self> {
        let (year, minor) = value.as_str()?.split_once('.')?;
        Some(Self { year: year.parse().ok()?, minor: minor.parse().ok()? })
    }

    fn to_json(&self) -> Value {
        Value::String(self.to_string())
    }
}

fn main() {
    let release = Release::from_json(&json!("2024.3")).unwrap();
    assert!(release > Release { year: 2024, minor: 1 });
    assert_eq!(release.to_json(), json!("2024.3"));
    assert_eq!(Release::from_json(&json!(3)), None);
}
```

`from_json` returning `None` becomes an `UNKNOWN_VERSION` issue.

[`Version`]: https://docs.rs/versioned-json/latest/versioned_json/trait.Version.html

## Custom version detection

By default the registry reads the top-level `"version"` field. Three builder options change that:

| Option                       | Use it when                                                              |
| ---------------------------- | ------------------------------------------------------------------------ |
| `version_field("name")`      | The key is not `version`, for example `_schemaVersion` to avoid clashing with a business field |
| `assume_version(v)`          | Legacy documents have no version yet; they are treated as `v`            |
| `resolve_version(\|doc\| ..)`  | The version is nested, encoded, or derived from the content              |

`resolve_version` returns `Option<Value>` and overrides `version_field`:

- `Some(raw)`: the registry converts it with `Version::from_json` and rejects an invalid value
  with `UNKNOWN_VERSION`.
- `None`: the registry falls back to `assume_version`, otherwise reports `MISSING_VERSION`.
- The function must be pure: the same input gives the same output, without side effects.
- It is also called on the migrated output, which must declare the latest version, so it has to
  read the document. A version known only from outside (a file name, an HTTP header) works as a
  fallback, such as `read_version(doc).or(external)`, never on its own: an external-only resolver
  makes every migrated run fail with `MIGRATION_OUTPUT_INVALID`.

`assume_version` must be registered and not newer than the latest version, which `build()`
checks. Bump it whenever you raise `latest`, and always write the version explicitly in new
documents: it is only a safety net for data that predates the field.

When several unmarked eras exist, a constant `assume_version` cannot classify them. Derive the
version from the document's shape instead; unlike `assume_version`, such a resolver never needs
maintenance, because it only distinguishes pre-marker history:

```rust
use serde_json::{Value, json};
use versioned_json::validation::from_fn;
use versioned_json::{Registry, Schema, Validation};

fn accept() -> impl versioned_json::Validator {
    from_fn(|doc: &Value| Validation::valid(doc.clone()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Era 1: no marker, no `language`. Era 2: no marker, has `language`.
    // Era 3 (current): explicit `_schemaVersion`.
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, accept()))
        .schema(Schema::new(2, accept()))
        .schema(Schema::new(3, accept()))
        // Each migration leaves the shape of its target era; the last one sets the marker,
        // which the resolver must find in the migrated output.
        .migration(versioned_json::Migration::new(1, 2, |mut doc: Value| {
            doc["language"] = json!("en");
            Ok(doc)
        }))
        .migration(versioned_json::Migration::new(2, 3, |mut doc: Value| {
            doc["_schemaVersion"] = json!(3);
            Ok(doc)
        }))
        .resolve_version(|doc| {
            let object = doc.as_object()?;
            match object.get("_schemaVersion") {
                Some(marker) => Some(marker.clone()),
                None if object.contains_key("language") => Some(json!(2)),
                None => Some(json!(1)),
            }
        })
        .build()?;

    let detected = |doc: Value| registry.process(doc).map(|processed| processed.meta.detected_version);
    assert_eq!(detected(json!({ "title": "old" })).unwrap(), 1);
    assert_eq!(detected(json!({ "title": "old", "language": "en" })).unwrap(), 2);
    assert_eq!(detected(json!({ "_schemaVersion": 3 })).unwrap(), 3);
    Ok(())
}
```

## Retiring versions

A version goes from active to field-deprecated to retired:

```text
introduced -> active -> field deprecated -> legacy (min_supported_version raised) -> deleted
```

- **Deprecate a field**: declare it on the schema where it becomes obsolete. Every document that
  still carries it gets a `DEPRECATED_FIELD` warning.
- **Retire a version**: when telemetry says no live document is still on version `n`, set
  `min_supported_version(n + 1)`. Documents declaring version `n` are now rejected with
  `UNSUPPORTED_LEGACY_VERSION` instead of being migrated, even though the schema and migration
  are still registered.
- **Delete it**: after the deprecation window, remove the schema, the migration and the fixtures,
  and keep one regression test that asserts the new error.

```rust
use serde_json::{Value, json};
use versioned_json::validation::from_fn;
use versioned_json::{Migration, Registry, Schema, Validation, codes};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, accept()))
        .schema(Schema::new(2, accept()))
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            Ok(doc)
        }))
        .min_supported_version(2)
        .build()?;

    let error = registry.process(json!({ "version": 1 })).unwrap_err();
    assert_eq!(error.errors[0].code, codes::UNSUPPORTED_LEGACY_VERSION);
    Ok(())
}
```

By default `min_supported_version` is the lowest registered version, and the chain is only
checked from there up.

## Hooks

Two optional hooks stream pipeline events into your logger or metrics, without iterating
`processed.warnings` and `processed.meta.applied_migrations` yourself:

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use versioned_json::validation::from_fn;
use versioned_json::{DeprecatedField, Migration, Registry, Schema, Validation};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let steps = Arc::new(AtomicUsize::new(0));
    let deprecations = Arc::new(AtomicUsize::new(0));
    let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));

    let registry = Registry::builder()
        .schema(Schema::new(1_u64, accept()))
        .schema(Schema::new(2, accept()).deprecate(DeprecatedField::new("title", 2)?))
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            Ok(doc)
        }))
        .on_migration({
            let steps = Arc::clone(&steps);
            move |step| {
                // e.g. metrics.increment("migration", step.from, step.to)
                steps.fetch_add(1, Ordering::Relaxed);
            }
        })
        .on_deprecation({
            let deprecations = Arc::clone(&deprecations);
            move |issue| {
                // e.g. log::warn!("{} {}", issue.code, issue.path)
                deprecations.fetch_add(1, Ordering::Relaxed);
            }
        })
        .build()?;

    registry.process(json!({ "version": 1, "title": "Hello" }))?;
    assert_eq!(steps.load(Ordering::Relaxed), 1);
    assert_eq!(deprecations.load(Ordering::Relaxed), 1);
    Ok(())
}
```

- `on_migration` fires once per applied step, in order, as soon as the whole chain succeeded, even
  when the migrated output then fails the version check or latest validation, so it always matches
  `applied_migrations`. It is not called when no step ran.
- `on_deprecation` fires once per reported warning, as soon as each walk finds it, whatever the
  outcome of the run. A path the source walk reported is not reported again by the latest walk.
- Hooks are plain `Fn + Send + Sync` closures that return nothing. A panic inside a hook is not
  caught.

## Validators

A [`Validator`] checks one raw `serde_json::Value` against the shape of one version and returns a
`Validation`: the normalized data plus warnings, or errors plus warnings. Validators must be pure.
A validator may normalize the document (for example fill in serde defaults), and the pipeline
continues with the data it returns. Deprecated fields are looked up before validation, so such
defaults never raise deprecation warnings.

| Validator             | Feature      | Reports                     | Codes                  | Normalizes the data                   |
| --------------------- | ------------ | --------------------------- | ---------------------- | ------------------------------------- |
| `SerdeValidator<T>`   | none         | the **first** problem only (fail-fast) | `SERDE_INVALID` | yes: `T` serialized back (defaults, renames) |
| `JsonSchemaValidator` | `jsonschema` | **every** error             | `JSONSCHEMA_<keyword>` | no: the input, unchanged              |
| `GardeValidator<T>`   | `garde`      | structure fail-fast, then **every** rule violation | `SERDE_INVALID`, `GARDE_INVALID` | yes: `T` serialized back |
| `from_fn(\|doc\| ..)`   | none         | whatever you return         | yours                  | yours                                 |

Every issue has a `path` in the crate's format (see [Deprecation path syntax](#deprecation-path-syntax)
for how keys are rendered). The one exception is a `garde` rule violation: `garde` 0.22 does not
expose path segments, so its paths come from `garde` and never quote a key. Pick fail-fast serde
for the simplest setup, and JSON Schema or `garde` when users must see all their mistakes at once.

### Serde types

Serde stops at the first problem, so an invalid document yields exactly one issue:

```rust
use serde::{Deserialize, Serialize};
use serde_json::json;
use versioned_json::Validator;
use versioned_json::validation::SerdeValidator;

#[derive(Serialize, Deserialize)]
struct Doc {
    title: String,
    #[serde(default)]
    tags: Vec<String>,
}

fn main() {
    let validator = SerdeValidator::<Doc>::new();

    // Defaults are applied to the data the pipeline continues with.
    let ok = validator.validate(&json!({ "title": "a" }));
    assert_eq!(ok.result, Ok(json!({ "title": "a", "tags": [] })));

    // One issue, with the path where deserialization stopped.
    let errors = validator.validate(&json!({ "title": 1, "tags": 2 })).result.unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "SERDE_INVALID");
    assert_eq!(errors[0].path, "title");
}
```

Mind the unknown fields: serde ignores them by default, and the data is `T` serialized back, so
**they are dropped**. For long-lived documents that is a data-loss footgun (an older reader would
delete fields added by a newer writer). Either reject them with `#[serde(deny_unknown_fields)]`,
or keep them by flattening the rest into a map:

```rust
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use versioned_json::Validator;
use versioned_json::validation::SerdeValidator;

#[derive(Serialize, Deserialize)]
struct Doc {
    title: String,
    #[serde(flatten)]
    rest: Map<String, Value>, // everything the type does not declare
}

fn main() {
    let validator = SerdeValidator::<Doc>::new();
    let input = json!({ "title": "a", "newerField": true });
    assert_eq!(validator.validate(&input).result, Ok(input));
}
```

### JSON Schema (feature `jsonschema`)

```rust
use serde_json::json;
use versioned_json::Validator;
use versioned_json::validation::JsonSchemaValidator;

fn main() -> Result<(), versioned_json::validation::InvalidSchemaError> {
    let validator = JsonSchemaValidator::new(&json!({
        "type": "object",
        "required": ["title"],
        "properties": { "tags": { "type": "array" } },
    }))?;

    // Every error is reported: one issue each, with `meta.schemaPath`.
    let errors = validator.validate(&json!({ "tags": 1 })).result.unwrap_err();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].code, "JSONSCHEMA_required");
    assert_eq!(errors[1].code, "JSONSCHEMA_type");
    assert_eq!(errors[1].path, "tags");
    Ok(())
}
```

The schema draft is detected from `$schema` (latest by default). Remote `$ref`s are not resolved.

### `garde` rules (feature `garde`)

Add `garde` with its `derive` feature to your own dependencies. The structure is checked with serde
first (one `SERDE_INVALID` issue on failure), then **every** `garde` violation becomes a
`GARDE_INVALID` issue (`garde` 0.22 does not expose which rule failed, so there is no per-rule
code):

```rust
use serde::{Deserialize, Serialize};
use serde_json::json;
use versioned_json::Validator;
use versioned_json::validation::GardeValidator;

#[derive(Serialize, Deserialize, garde::Validate)]
struct Signup {
    #[garde(length(min = 3))]
    username: String,
    #[garde(range(min = 18))]
    age: u8,
}

fn main() {
    let validator = GardeValidator::<Signup>::new();

    let errors = validator
        .validate(&json!({ "username": "al", "age": 12 }))
        .result
        .unwrap_err();
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|error| error.code == "GARDE_INVALID"));

    // A structural failure is a single serde issue.
    let errors = validator.validate(&json!({ "username": 1 })).result.unwrap_err();
    assert_eq!(errors[0].code, "SERDE_INVALID");
}
```

### Your own validator

For a closure, use `from_fn`. For a reusable type, implement the trait; it is one method:

```rust
use serde_json::{Value, json};
use versioned_json::{Issue, Validation, Validator};

struct RequiresName;

impl Validator for RequiresName {
    fn validate(&self, input: &Value) -> Validation {
        if input.get("name").is_some_and(Value::is_string) {
            Validation::valid(input.clone())
        } else {
            Validation::invalid(vec![
                Issue::error("REQUIRED", "Field \"name\" is required.").with_path("name"),
            ])
        }
    }
}

fn main() {
    assert!(RequiresName.validate(&json!({ "name": "a" })).is_valid());

    let result = RequiresName.validate(&json!({}));
    assert_eq!(result.result.unwrap_err()[0].code, "REQUIRED");

    // Warnings never block, and travel with either outcome.
    let with_warning = Validation::valid(json!({}))
        .with_warnings(vec![Issue::warning("LEGACY_SHAPE", "Old export format.")]);
    assert!(with_warning.is_valid());
}
```

`Validator` is implemented for `Box<T>`, `Arc<T>` and `&T`, so shared validators are easy.

[`Validator`]: https://docs.rs/versioned-json/latest/versioned_json/trait.Validator.html

## Deprecation path syntax

A deprecation `path` says where in a document a deprecated value can live. The grammar is
intentionally tiny, and it is checked when you build the `DeprecatedField` (an invalid path is a
`PathError`, never a silent no-op):

| Pattern                     | Matches                                                        |
| --------------------------- | -------------------------------------------------------------- |
| `title`                     | The `title` key at the root                                    |
| `meta.author.name`          | A nested object key, dot-separated                             |
| `tags[0]`                   | The first element of the `tags` array                          |
| `items[*].sub.flag`         | The `sub.flag` key on every element of `items`                 |
| `parents[*].children[*].id` | A wildcard at every array level, most useful for legacy renames |
| `["a.b"]`, `meta["*"]`      | A quoted key: a JSON string literal in brackets addresses any key, even one with `.`, `[`, `]`, `"`, a lone `*` or surrounding spaces |

No other operators exist: no slices, no regex, no conditional selectors. If you need more, build
the list of `DeprecatedField`s dynamically. A field that is absent, or a path that does not fit
the document, simply produces no warning; a key present with `null` counts as present, and `[*]`
only matches arrays.

These are rejected with a `PathError`: a key glued to `]` (`a[0]b`, write `a[0].b`), a bare key
with leading or trailing whitespace (`" items"`, `items[*]. name`), and a bare `*` (`*`, `a.*.b`;
write `[*]` for every array element or `["*"]` for the literal key).

Concrete paths in warnings and validator issues use the same notation: a key is quoted as
`["…"]` (JSON-escaped) only when it is empty, equals `*`, contains `.`, `[`, `]` or `"`, or has
leading or trailing whitespace; indices render as `[n]`. Every other path reads as above, for
example `items[0].sub.flag`.

### What a deprecation warning looks like at runtime

Wildcards are expanded against the actual data, so there is one warning per concrete hit. The
message and `meta` are identical to the TypeScript library:

```rust
use serde_json::{json, to_value};
use versioned_json::DeprecatedField;
use versioned_json::deprecation::collect_deprecation_warnings;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fields = [DeprecatedField::new("parents[*].children[*].oldId", 3_u64)?
        .with_planned_removal(5)
        .with_replacement("parents[*].children[*].id")
        .with_reason("renamed for clarity")];
    let doc = json!({ "parents": [{ "children": [{}, { "oldId": "x" }] }] });

    let warnings = collect_deprecation_warnings(&doc, &fields);

    assert_eq!(
        to_value(&warnings)?,
        json!([{
            "severity": "warning",
            "code": "DEPRECATED_FIELD",
            "message": "Field \"parents[0].children[1].oldId\" is deprecated since version 3 \
                        and is scheduled for removal in version 5; \
                        use \"parents[*].children[*].id\" instead (renamed for clarity).",
            "path": "parents[0].children[1].oldId",
            "meta": {
                "declaredPath": "parents[*].children[*].oldId",
                "sinceVersion": 3,
                "plannedRemovalVersion": 5,
                "replacement": "parents[*].children[*].id",
                "reason": "renamed for clarity"
            }
        }])
    );
    Ok(())
}
```

`plannedRemovalVersion`, `replacement` and `reason` appear in `meta` and in the message only when
set. The registry uses the same function: the warnings in `Processed::warnings` have this shape,
plus the `stage` of the walk that found them (`source` for the source schema's fields, `migrated`
for the latest schema's).

## Command-line upgrader

With the `cli` feature, `versioned_json::cli::run` turns a registry into a ready-made `upgrade`
command. A Rust program cannot load a registry at runtime, so you build your own small binary that
links its registry:

```rust,no_run
use std::process::ExitCode;

use serde_json::{Value, json};
use versioned_json::validation::from_fn;
use versioned_json::{Migration, Registry, Schema, Validation, cli};

fn main() -> Result<ExitCode, versioned_json::RegistryError> {
    let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, accept()))
        .schema(Schema::new(2, accept()))
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!(2);
            Ok(doc)
        }))
        .build()?;

    Ok(cli::run(&registry, std::env::args_os().skip(1)))
}
```

A complete one lives in [`examples/upgrade.rs`](examples/upgrade.rs):

```sh
cargo run --example upgrade --features cli -- --help
echo '{"version":1,"theme":"dark"}' | cargo run --example upgrade --features cli -- - --pretty
```

```text
{
  "version": 3,
  "appearance": {
    "theme": "dark",
    "density": "comfortable"
  }
}
meta  detected=1 target=3 steps=2
```

The migrated document goes to stdout (or `--out`); warnings, errors and a one-line summary go to
stderr.

| Option           | Effect                                                        |
| ---------------- | ------------------------------------------------------------- |
| `<input>`        | Path to a JSON file, or `-` to read from stdin                |
| `--out <path>`   | Write the migrated document to this file instead of stdout    |
| `--pretty`       | Pretty-print the output (2-space indent)                      |
| `--quiet`        | Suppress warnings on stderr                                   |
| `--allow-failed` | Exit `0` even when the document fails                         |
| `-h`, `--help`   | Show the usage text                                           |

Exit codes are a stable contract, so scripts can branch on them:

| Code | Meaning                                                                                  |
| ---- | ---------------------------------------------------------------------------------------- |
| `0`  | Success (or a failed document with `--allow-failed`)                                     |
| `1`  | The document failed validation or migration                                              |
| `2`  | Misuse: bad arguments, unreadable input, invalid JSON, an output that cannot be written  |

`cli::run_with_io` takes explicit streams, which is what you want in tests.

## Typed output

`process` returns a `serde_json::Value`. When you want your latest domain type directly, use
`process_into`: it runs the same pipeline, then deserializes the result.

```rust
use serde::{Deserialize, Serialize};
use serde_json::json;
use versioned_json::validation::SerdeValidator;
use versioned_json::{Registry, Schema, codes};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    version: u64,
    title: String,
}

#[derive(Debug, Deserialize)]
struct Other {
    #[allow(dead_code)]
    count: u32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let registry = Registry::builder()
        .schema(Schema::new(1_u64, SerdeValidator::<Note>::new()))
        .build()?;

    let processed = registry.process_into::<Note>(json!({ "version": 1, "title": "Hi" }))?;
    assert_eq!(processed.data, Note { version: 1, title: "Hi".to_owned() });

    // A type the document does not fit is a `VALIDATION_FAILED` issue, with the path.
    let error = registry
        .process_into::<Other>(json!({ "version": 1, "title": "Hi" }))
        .unwrap_err();
    assert_eq!(error.errors[0].code, codes::VALIDATION_FAILED);
    Ok(())
}
```

The type does not have to be the validator's type: it can be any `DeserializeOwned` type that the
latest document fits. `Processed`, `ProcessError` and `AppliedMigration` also implement `Serialize`
with the TypeScript field names (`detectedVersion`, `targetVersion`, `appliedMigrations`), so you
can log or return them as they are.

## Differences from the TypeScript library

The Rust crate follows the same lifecycle, codes, issue shape and path grammar; the conformance
suite in `tests/conformance.rs` ports the TypeScript recipe integration tests and fixtures. These
are the intentional differences:

- **Rust-shaped API.** A `Registry::builder()` instead of an options object; versions are a trait
  (`Version`, ordered by `Ord`) instead of a comparator; documents are `serde_json::Value`;
  `process` returns a `Result`; `process_into` returns your typed result.
  `resolve_version` returns `Option<Value>`, and `RegistryError` messages follow Rust style.
- **Validator adapters are Rust ones.** `SerdeValidator`, `JsonSchemaValidator` and
  `GardeValidator` replace the Zod adapter, with codes `SERDE_INVALID`, `JSONSCHEMA_<keyword>` and
  `GARDE_INVALID` instead of `ZOD_<code>`. The structural issue message of a malformed document is
  therefore serde's, not Zod's.
- **No writer-exactness utilities.** The TypeScript guard (`collectUndeclaredPaths`,
  `assertWriterExact`) inspects Zod schemas and has no counterpart here. For the read side, see
  the note about unknown fields in [Serde types](#serde-types).
- **The CLI has no `--registry` flag.** A Rust binary cannot load a registry at runtime: you build
  your own binary and pass the registry to `cli::run`. JSON numbers also keep Rust's formatting
  (`1.0` stays `1.0`, where JavaScript prints `1`).

## Comparison with existing crates

Several crates cover versioned data in Rust, and they are good at what they do. The table is based
on the README and documentation of the versions listed, and it only states what those documents
describe.

| Crate | Version checked | Approach |
| ----- | --------------- | -------- |
| [`version-migrate`](https://crates.io/crates/version-migrate) | 0.22.0 | Versioned DTO structs with `#[derive(Versioned)]` and migrations between them into a domain model; also file and directory storage with atomic writes and path management |
| [`obake`](https://crates.io/crates/obake) | 1.0.5 | A procedural macro that declares one data structure and generates a type per semver version, with `From` conversions between them |
| [`magic_migrate`](https://crates.io/crates/magic_migrate) | 2.0.0 | `TryMigrate` derive over a chain of serde structs; the default deserializer is TOML, others can be configured |
| [`versionize`](https://crates.io/crates/versionize) | 0.2.0 | Version-tolerant binary (bincode) serialization with per-field version ranges, built for Firecracker snapshots and described as experimental outside that use |
| [`serde-evolve`](https://crates.io/crates/serde-evolve) | 0.1.0 | A derive macro that builds a representation enum from a chain of version DTOs, using `From`/`TryFrom` between them |

What they have in common is that each version is a **Rust type** and the migration path is checked
by the compiler. If that is what you want (typed structs all the way, compile-time guarantees,
or, for `versionize`, compact binary snapshots), they are a better fit than this crate.

`versioned-json` makes a different trade: the documents stay **untyped JSON**, and the registry is
built at runtime. That buys the things below. Their README and rustdoc do not describe them, which
is not a criticism, because they solve a different problem:

| Need                                              | `versioned-json`                                                  |
| ------------------------------------------------- | ----------------------------------------------------------------- |
| Field deprecations that warn, with paths and removal plan | `DeprecatedField`, `DEPRECATED_FIELD` warnings, hooks      |
| Retiring old versions while keeping their migrations | `min_supported_version`, `UNSUPPORTED_LEGACY_VERSION`          |
| Errors and warnings as data with stable codes and paths | `Issue`, `codes`, identical to the TypeScript library        |
| Pluggable validation (serde, JSON Schema, `garde`, your own) | `Validator`, which can normalize data and report every error |
| Custom version detection for legacy documents     | `resolve_version`, `assume_version`, `version_field`              |
| Any ordered version scheme                        | the `Version` trait (integers, strings, semver, your own)         |
| A ready-made upgrade command                      | `cli::run`                                                        |
| The same behavior as a TypeScript service         | shared codes, issue shape, path grammar and conformance fixtures  |

Pick it when documents cross a language or process boundary, when you must report problems to the
author of the document, or when old versions have to be retired on a schedule.

## Minimum supported Rust version

The minimum supported Rust version is **1.85** (edition 2024). CI builds the library on it.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the quality gate, the commit
convention and the project policy for new behavior. Changes are listed in
[CHANGELOG.md](CHANGELOG.md).

## License

MIT, see [LICENSE](LICENSE).
