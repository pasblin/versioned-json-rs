# Contributing

Thanks for helping. This guide covers the checks a change must pass, the commit convention and the
project policy for new behavior.

## Set up

Enable the versioned git hooks once per clone:

```sh
git config core.hooksPath .githooks
```

- `pre-commit` runs `cargo fmt --all -- --check` and clippy.
- `commit-msg` enforces [Conventional Commits](https://www.conventionalcommits.org).

The minimum supported Rust version is 1.85 (edition 2024).

## Quality gate

Every change must pass these four commands. CI runs the same ones:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

Use `--all-features`: the README and some doctests need the optional features, so `cargo test`
without it is not a supported gate.

CI also runs these. They are optional locally, and each needs its tool installed:

```sh
cargo hack check --feature-powerset --no-dev-deps   # every feature combination builds
cargo deny check                                    # advisories, licenses, bans, sources
cargo llvm-cov --all-features --fail-under-lines 90 # coverage
```

The Rust snippets in `README.md` are compiled as doctests, so keep them compiling.

## Commits

- Use Conventional Commits: `type(scope): subject`, with `build`, `chore`, `ci`, `docs`, `feat`,
  `fix`, `perf`, `refactor`, `revert`, `style` or `test` as the type. The subject is at most 100
  characters. Example: `feat(registry): add the process pipeline`.
- Keep commits small and reviewable: a unit of behavior together with its tests and docs.
- The release tooling reads these messages to compute the next version and the changelog, so mark
  breaking changes with `!` or a `BREAKING CHANGE:` footer.

## Project policy for new behavior

1. **Test first.** Write the failing test, watch it fail, then make it pass. Test through the
   public API. Assert every observable effect of the rule: output, issue codes, paths and metadata.
2. **Keep old behavior.** For each existing command, option or message your change touches, add a
   test that proves its previous behavior still holds.
3. **Never panic in library code.** Clippy denies `unwrap`, `expect`, `panic` and indexing outside
   tests. Report problems as `Result` values or issues.
4. **Codes are a contract.** Never change the meaning of a published code. Adding one is fine.
5. **Document every public item** with rustdoc and a compiled example, and update the README and
   `CHANGELOG.md` when behavior users see changes. Add a help text entry when you add a CLI option.
6. **Extend through traits and features.** Optional adapters live behind Cargo features and
   depend on the core, never the reverse. Add a trait only where there is a real variation point.
7. **Use real fixtures.** Regression tests for migrations should include documents of the old
   versions, under `tests/fixtures/`.

## Releasing

Releases are automated with [release-plz](https://release-plz.dev) from Conventional Commits.
Publishing is a maintainer decision.

- `release-pr` opens or updates a pull request that bumps the version and the changelog.
  Merging that pull request publishes to crates.io, tags the commit and creates the GitHub
  release. `cargo-semver-checks` runs on every release pull request.
- Publishing uses crates.io trusted publishing (OIDC), so there is no registry token secret.
- Both release jobs are skipped until the repository variable `RELEASE_PLZ_ENABLED` is `true`.
  Before enabling it:
  1. Publish the first version by hand with `cargo publish`; crates.io cannot trusted-publish a
     new crate.
  2. Add this repository and the `release.yml` workflow as a trusted publisher on crates.io.
  3. Enable "Allow GitHub Actions to create and approve pull requests" in the repository settings.

The configuration is in `release-plz.toml` and `.github/workflows/release.yml`.
