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

# Only the layer rules of architecture.toml.
layers:
    cargo test -p secret-steward --test architecture

deny:
    cargo deny check

# The plugin as Claude Code reads it, and its hook tests.
plugin:
    claude plugin validate plugin
    claude plugin validate .
    claude plugin test plugin

check-docs:
    scripts/check-docs

actionlint:
    actionlint

# brew style and audit through a throwaway local tap.
formula-audit:
    scripts/formula-audit

# The gate. Nothing in it is skipped when a tool is missing: install what it names.
ci: lint test deny plugin check-docs actionlint

# Opens the real window with a fake secret and a fake command. Needs a finger or the Mac password.
try-window:
    cargo run -q -p steward-mac --example window

# Shows the prompt for a value in this terminal. Type something made up
try-typing:
    cargo run -q -p secret-steward --example typing
