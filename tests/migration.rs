//! Migrations and the migrator, exercised through the public API only.

use std::error::Error as _;
use std::fmt;

use serde_json::{Value, json};
use versioned_json::migration::{AppliedMigration, MigrateError, Migrated, Migration, Migrator};
use versioned_json::{BoxError, RegistryError, codes};

fn add_field(from: u64, to: u64, key: &'static str, value: Value) -> Migration<u64> {
    Migration::new(from, to, move |mut doc: Value| {
        if let Some(object) = doc.as_object_mut() {
            object.insert(key.to_owned(), value.clone());
        }
        Ok(doc)
    })
}

fn identity(from: u64, to: u64) -> Migration<u64> {
    Migration::new(from, to, Ok)
}

#[allow(clippy::expect_used, reason = "test helper")]
fn chain() -> Migrator<u64> {
    Migrator::new(vec![
        add_field(1, 2, "bar", json!("b")),
        add_field(2, 3, "baz", json!(true)),
        add_field(3, 4, "qux", json!([])),
    ])
    .expect("a forward chain builds")
}

fn applied(from: u64, to: u64) -> AppliedMigration<u64> {
    AppliedMigration::new(from, to)
}

#[derive(Debug)]
struct Kaboom;

impl fmt::Display for Kaboom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("kaboom")
    }
}

impl std::error::Error for Kaboom {}

// --- Migration ---------------------------------------------------------------------------------

#[test]
fn migration_exposes_its_versions_and_applies_its_step() {
    let migration = add_field(1, 2, "bar", json!("default"));
    assert_eq!(*migration.from(), 1);
    assert_eq!(*migration.to(), 2);
    let out = migration.apply(json!({ "foo": 1 })).expect("step succeeds");
    assert_eq!(out, json!({ "foo": 1, "bar": "default" }));
}

#[test]
fn migration_apply_propagates_the_step_error() {
    let migration = Migration::new(1_u64, 2, |_doc| Err::<Value, BoxError>(Box::new(Kaboom)));
    let err = migration.apply(json!({})).expect_err("step fails");
    assert_eq!(err.to_string(), "kaboom");
}

#[test]
fn migration_debug_shows_both_versions() {
    let rendered = format!("{:?}", identity(1, 2));
    assert!(rendered.contains("Migration"), "{rendered}");
    assert!(rendered.contains("from: 1"), "{rendered}");
    assert!(rendered.contains("to: 2"), "{rendered}");
}

// --- AppliedMigration --------------------------------------------------------------------------

#[test]
fn applied_migration_serializes_versions_as_json() {
    let step = applied(1, 2);
    assert_eq!(
        serde_json::to_value(&step).expect("serializes"),
        json!({ "from": 1, "to": 2 })
    );
    let named = AppliedMigration::new("1.0".to_owned(), "2.0".to_owned());
    assert_eq!(
        serde_json::to_value(&named).expect("serializes"),
        json!({ "from": "1.0", "to": "2.0" })
    );
}

#[test]
fn applied_migration_has_public_fields_and_value_semantics() {
    let step = applied(3, 4);
    assert_eq!((step.from, step.to), (3, 4));
    assert_eq!(step.clone(), step);
    assert_ne!(step, applied(3, 5));
}

// --- Migrator construction ---------------------------------------------------------------------

#[test]
fn new_rejects_duplicate_from_versions() {
    let err = Migrator::new(vec![identity(1, 2), identity(1, 3)]).expect_err("duplicate");
    assert_eq!(
        err,
        RegistryError::DuplicateMigration {
            from: "1".to_owned()
        }
    );
}

#[test]
fn new_rejects_migrations_that_do_not_move_forward() {
    let backwards = Migrator::new(vec![identity(2, 1)]).expect_err("backwards");
    assert_eq!(
        backwards,
        RegistryError::NonForwardMigration {
            from: "2".to_owned(),
            to: "1".to_owned()
        }
    );
    let sideways = Migrator::new(vec![identity(2, 2)]).expect_err("sideways");
    assert_eq!(
        sideways,
        RegistryError::NonForwardMigration {
            from: "2".to_owned(),
            to: "2".to_owned()
        }
    );
}

#[test]
fn new_checks_direction_before_duplicates() {
    let err =
        Migrator::new(vec![identity(1, 2), identity(1, 2), identity(5, 4)]).expect_err("invalid");
    assert!(
        matches!(err, RegistryError::NonForwardMigration { .. }),
        "{err:?}"
    );
}

#[test]
fn new_accepts_an_empty_list() {
    let migrator = Migrator::<u64>::new(Vec::new()).expect("empty is fine");
    assert!(!migrator.has_from(&1));
}

// --- Lookup ------------------------------------------------------------------------------------

#[test]
fn has_from_reports_the_indexed_source_versions() {
    let migrator = Migrator::new(vec![identity(1, 2), identity(2, 3)]).expect("builds");
    assert!(migrator.has_from(&1));
    assert!(migrator.has_from(&2));
    assert!(!migrator.has_from(&3));
}

#[test]
fn migration_from_returns_the_indexed_migration() {
    let migrator = Migrator::new(vec![identity(1, 2), identity(2, 4)]).expect("builds");
    let found = migrator.migration_from(&2).expect("indexed");
    assert_eq!((*found.from(), *found.to()), (2, 4));
    assert!(migrator.migration_from(&4).is_none());
}

// --- migrate -----------------------------------------------------------------------------------

#[test]
fn migrate_returns_the_input_unchanged_for_the_same_version() {
    let out = chain()
        .migrate(json!({ "foo": 1 }), &2, &2)
        .expect("same version");
    assert_eq!(out.data, json!({ "foo": 1 }));
    assert!(out.applied.is_empty());
}

#[test]
fn migrate_walks_the_chain_and_reports_the_trace() {
    let out = chain().migrate(json!({ "foo": 7 }), &1, &4).expect("chain");
    assert_eq!(
        out.data,
        json!({ "foo": 7, "bar": "b", "baz": true, "qux": [] })
    );
    assert_eq!(
        out.applied,
        vec![applied(1, 2), applied(2, 3), applied(3, 4)]
    );
}

#[test]
fn migrate_stops_at_an_intermediate_target() {
    let out = chain()
        .migrate(json!({ "foo": 7 }), &2, &3)
        .expect("one step");
    assert_eq!(out.data, json!({ "foo": 7, "baz": true }));
    assert_eq!(out.applied, vec![applied(2, 3)]);
}

#[test]
fn migrate_reports_a_gap_with_the_cursor_and_the_target() {
    let migrator = Migrator::new(vec![identity(1, 2), identity(3, 4)]).expect("builds");
    let err = migrator.migrate(json!({}), &1, &4).expect_err("gap");
    assert!(
        matches!(err, MigrateError::Gap { from: 2, to: 4 }),
        "{err:?}"
    );
    assert_eq!(err.to_string(), "missing migration from version 2 to 4");
    assert_eq!(err.code(), codes::MIGRATION_GAP);
}

#[test]
fn migrate_reports_a_gap_when_there_is_no_migration_at_all() {
    let err = Migrator::<u64>::new(Vec::new())
        .expect("builds")
        .migrate(json!({}), &1, &2)
        .expect_err("gap");
    assert!(
        matches!(err, MigrateError::Gap { from: 1, to: 2 }),
        "{err:?}"
    );
}

#[test]
fn migrate_wraps_a_failing_step_and_preserves_its_source() {
    let migrator = Migrator::new(vec![
        identity(1, 2),
        Migration::new(2, 3, |_doc| Err::<Value, BoxError>(Box::new(Kaboom))),
    ])
    .expect("builds");
    let err = migrator.migrate(json!({}), &1, &3).expect_err("fails");
    assert!(
        matches!(err, MigrateError::Failed { from: 2, to: 3, .. }),
        "{err:?}"
    );
    assert_eq!(err.to_string(), "migration from version 2 to 3 failed");
    assert_eq!(err.code(), codes::MIGRATION_FAILED);
    let source = err.source().expect("source is preserved");
    assert_eq!(source.to_string(), "kaboom");
    assert!(source.downcast_ref::<Kaboom>().is_some());
}

#[test]
fn migrate_reports_a_gap_when_the_chain_overshoots_the_target() {
    let migrator = Migrator::new(vec![identity(1, 3)]).expect("builds");
    let err = migrator.migrate(json!({}), &1, &2).expect_err("overshoot");
    assert!(
        matches!(err, MigrateError::Gap { from: 1, to: 2 }),
        "{err:?}"
    );
}

#[test]
fn migrate_detects_an_overshoot_before_running_the_step() {
    let overshooting = Migration::new(1_u64, 3, |_doc: Value| -> Result<Value, BoxError> {
        Err("the overshooting step must not run".into())
    });
    let migrator = Migrator::new(vec![overshooting]).expect("builds");
    let err = migrator.migrate(json!({}), &1, &2).expect_err("overshoot");
    assert!(
        matches!(err, MigrateError::Gap { from: 1, to: 2 }),
        "{err:?}"
    );
}

#[test]
fn migrate_rejects_a_backwards_request() {
    let migrator = Migrator::new(vec![identity(1, 2)]).expect("builds");
    let err = migrator.migrate(json!({}), &3, &1).expect_err("backwards");
    assert!(
        matches!(err, MigrateError::Backwards { from: 3, to: 1 }),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "cannot migrate backwards from version 3 to 1"
    );
    assert_eq!(err.code(), codes::INVALID_REGISTRY);
}

#[test]
fn migrate_supports_string_versions() {
    let migrator =
        Migrator::new(vec![Migration::new("a".to_owned(), "b".to_owned(), Ok)]).expect("builds");
    let out: Migrated<String> = migrator
        .migrate(json!(1), &"a".to_owned(), &"b".to_owned())
        .expect("migrates");
    assert_eq!(
        out.applied,
        vec![AppliedMigration::new("a".to_owned(), "b".to_owned())]
    );
}

// --- Thread safety -----------------------------------------------------------------------------

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn migrator_and_its_results_are_send_and_sync() {
    assert_send_sync::<Migrator<u64>>();
    assert_send_sync::<Migration<u64>>();
    assert_send_sync::<MigrateError<u64>>();
    assert_send_sync::<Migrated<u64>>();
}
