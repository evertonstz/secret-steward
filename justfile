# Single entry point for humans, agents and CI. `just` lists recipes.
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

fmt:
    cargo fmt --all

lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

# All Rust tests, the shared plug tests and the layer check among them.
test:
    cargo test --workspace

# The process tests alone. They run the fake helper, which `cargo test --test program` does not build again.
test-program:
    cargo build -p secret-steward --examples
    cargo test -p secret-steward --test program

# As Homebrew builds it: a release links other things than a test build does, and the build runs in a sandbox.
release-build:
    touch crates/steward-mac/build.rs
    sandbox-exec -p '(version 1)(allow default)' cargo build --release --locked -p secret-steward -p steward-checker

# Only the rules of architecture.toml, and what Rust and TypeScript must both say.
layers:
    cargo test -p secret-steward --test architecture --test languages

deny:
    cargo deny check

# The plugin as Claude Code reads it, what it can reach, and its hook tests. Not strict, a type error is a warning.
plugin:
    claude plugin validate --strict plugin
    claude plugin validate --strict .
    scripts/plugin-reach
    claude plugin test plugin

check-docs:
    scripts/check-docs
    scripts/guide-needed --check

actionlint:
    actionlint

# The git guard for agents, against commands it must stop and let through.
check-guard:
    scripts/check-guard

# The git hooks run this gate before a push. A clone has none until `lefthook install`.
check-hooks:
    @test -f "$(git rev-parse --git-path hooks)/pre-push" || { echo "git hooks are missing. Run: lefthook install" >&2; exit 1; }

# brew style and audit through a throwaway local tap.
formula-audit:
    scripts/formula-audit

# The gate. Nothing in it is skipped when a tool is missing: install what it names.
ci: check-hooks lint test release-build deny plugin check-docs check-guard actionlint

# Opens the real window with a fake secret and a fake command. Needs a finger or the Mac password.
try-window:
    cargo run -q -p steward-mac --example window

# Opens the window with made-up secrets. Its buttons do nothing but print.
try-secrets:
    cargo run -q -p steward-mac --example secrets
