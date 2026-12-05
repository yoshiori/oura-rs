# CLAUDE.md

Guidance for Claude Code (and other contributors) working in this repository.

`ouraring` is an unofficial, typed async Rust client for the Oura Ring API v2;
`ouraring-cli` is a small command-line tool (binary `ouraring`) built on it.

## Commands

```sh
cargo build --workspace
cargo test --workspace --all-features
cargo test -p ouraring <test_name>            # a single test (substring match)
cargo test --workspace -- --ignored           # live tests against the Oura sandbox (network)
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo package --list -p ouraring --allow-dirty  # check what ships to crates.io
```

MSRV is 1.89 (checked in CI); develop on stable. There is no `rust-toolchain.toml`.

## Repository layout

- `Cargo.toml`: workspace root; shared package metadata and lints
- `crates/ouraring/`: the library crate
- `crates/ouraring-cli/`: the CLI crate (binary `ouraring`)
- `spec/openapi-<version>.json`: the Oura OpenAPI spec, the source of truth for types
- `.github/workflows/ci.yml`: fmt, clippy, test (stable and MSRV), doc, package
- `LICENSE-MIT`, `LICENSE-APACHE`: symlinked into each crate so they ship in the package
- `CHANGELOG.md`: Keep a Changelog; add entries under `[Unreleased]`

## Conventions

- Code, comments, commit messages and PR text are in English. Comment only where
  the "why" is not obvious.
- TDD for anything with logic. Tests are pure: no network, no clock, no
  `~/.config`. Pass `now` / `today` in as arguments.
- Network tests against the Oura sandbox are `#[ignore]`.
- Zero warnings: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --all-features -- -D warnings` and
  `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` must pass.
- Never print or log tokens or client secrets. Types holding them redact them in `Debug`.
- `reqwest` / `tokio` types must not appear in the library's public API.
- Public response types are `#[non_exhaustive]`. Unknown enum values and unknown
  fields must not break parsing.
- `spec/openapi-<version>.json` is the source of truth for types. Never edit it by hand.
- One branch and one PR per change. Commit messages explain why.
