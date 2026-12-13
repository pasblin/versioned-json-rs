# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-13

### Fixed

- `meta.cause` of a `MIGRATION_FAILED` issue is cut at 10,000 characters (plus `…`), so a
  migration that puts the document in its error message no longer makes every failed result
  unbounded. Matches the TypeScript library.

## [0.1.0] - 2026-12-13

### Added

- Initial release: the lifecycle toolkit for versioned JSON documents, the Rust redesign of the
  TypeScript library `@pasblin/versioned-json`.
- `Registry` and `RegistryBuilder`: register one `Schema` per version and the `Migration`s between
  them, then call `process` to detect the version, validate, migrate to the latest version and
  report deprecations. The configuration is checked when the registry is built: duplicate
  schemas or migrations, a missing schema for the latest, minimum supported or assumed version or
  for either end of a migration, and gaps in the migration chain are a `RegistryError`.
- The migrated output must declare the latest version (`MIGRATION_OUTPUT_INVALID` with `expected`
  and `actual` in `meta`), and a run with `strict_source(false)` blames a bad input with
  `source`-stage errors instead of blaming the migration.
- `process` returns `Result<Processed, ProcessError>`: problems are data, with the warnings kept on
  both outcomes. `process_into` deserializes the result into your own type.
- Version detection through `version_field` (default `"version"`), `resolve_version` and
  `assume_version`, and version retirement through `min_supported_version`.
- `Version` trait with implementations for the integer types, `String`, and `semver::Version`
  (feature `semver`); ordering comes from `Ord`.
- `Issue`, `Severity`, `Stage` and the stable codes in `codes`: `MISSING_VERSION`,
  `UNKNOWN_VERSION`, `FUTURE_VERSION`, `UNSUPPORTED_LEGACY_VERSION`, `MIGRATION_GAP`,
  `MIGRATION_FAILED`, `MIGRATION_OUTPUT_INVALID`, `VALIDATION_FAILED`, `INVALID_REGISTRY` and
  `DEPRECATED_FIELD`. Validator issues and deprecation warnings carry the `stage` (`source` or
  `migrated`) that produced them, and warnings keep the order they were produced in.
- Field deprecations: `DeprecatedField` with a small path grammar (`a.b`, `tags[0]`,
  `items[*].x`, nested wildcards, quoted keys such as `["a.b"]`), planned removal version,
  replacement and reason. Deprecated fields are looked up in unvalidated data, so validator
  defaults never warn, and a field deprecated in both the source and the latest schema is
  reported once. Warning messages, `meta` and paths match the TypeScript library.
- One issue path notation everywhere: keys that need it are quoted as `["…"]`.
- Observability hooks `on_migration` (once per applied step, as soon as the chain succeeds) and
  `on_deprecation` (once per reported warning).
- Validators: the `Validator` trait, `from_fn`, `SerdeValidator` (fail-fast, `SERDE_INVALID`),
  `JsonSchemaValidator` (feature `jsonschema`, every error, `JSONSCHEMA_<keyword>`) and
  `GardeValidator` (feature `garde`, every rule violation, `GARDE_INVALID`).
- `cli` module (feature `cli`): `cli::run` and `cli::run_with_io` provide the `upgrade` command
  (`<input>` or `-`, `--out`, `--pretty`, `--quiet`, `--allow-failed`, `--help`) for your own
  binary, with the stable exit codes `0`, `1` and `2`. See `examples/upgrade.rs`.
- Feature `preserve_order` keeps JSON object keys in document order (enabled by `cli`).
- A conformance suite that ports the TypeScript recipe integration tests and fixtures.
- Minimum supported Rust version: 1.85.
- Intentional differences from the TypeScript library: writer-exactness utilities are not part of
  this crate, the CLI has no `--registry` flag, and `garde` rule violations keep `garde`'s own
  path rendering.

[Unreleased]: https://github.com/pasblin/versioned-json-rs/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/pasblin/versioned-json-rs/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/pasblin/versioned-json-rs/releases/tag/v0.1.0
