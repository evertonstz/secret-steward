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
    cargo deny --manifest-path crates/steward-web-ui/Cargo.toml check

# The plugin as Claude Code reads it, what it can reach, what nothing in it uses, and its hook tests. Not strict, a type
# error is a warning.
plugin:
    claude plugin validate --strict plugin
    claude plugin validate --strict .
    scripts/plugin-reach
    scripts/unused-exports
    claude plugin test plugin

check-docs:
    scripts/check-docs
    scripts/docs-needed --check

# Each commit that is not on GitHub yet: what the commit hook saw may have been amended since.
check-commits:
    @if git rev-parse -q --verify origin/main >/dev/null; then scripts/docs-needed --commits origin/main..HEAD; else echo "check-commits: NOT CHECKED, this clone has no origin/main"; fi

actionlint:
    actionlint

# The git guard for agents, against commands it must stop and let through.
check-guard:
    scripts/check-guard

# The git hooks run this gate before a push. A clone has none until `lefthook install`.
check-hooks:
    @for h in pre-commit commit-msg pre-push; do grep -qs "run \"$h\"" "$(git rev-parse --git-path hooks)/$h" || { echo "the git hook $h is missing or is not lefthook's. Run: lefthook install" >&2; exit 1; }; done

# brew style and audit through a throwaway local tap.
formula-audit:
    scripts/formula-audit

# The gate. Nothing in it is skipped when a tool is missing: install what it names.
ci: check-hooks lint test release-build deny plugin check-docs check-commits check-guard actionlint

# The browser page (D143): built to WebAssembly by Trunk with the page's own pinned compiler
# (crates/steward-web-ui/rust-toolchain.toml), then copied into crates/steward-web/page, which the helper embeds. Needs
# rustup and trunk 0.22.3 on PATH; Homebrew's cargo has no WebAssembly target.
page: page-rules
    @command -v rustup >/dev/null || { echo "page: rustup is not on PATH; the page's compiler comes from crates/steward-web-ui/rust-toolchain.toml" >&2; exit 1; }
    @[ "$(trunk --version 2>/dev/null)" = "trunk 0.22.3" ] || { echo "page: needs trunk 0.22.3 on PATH, found: $(trunk --version 2>&1 || true)" >&2; exit 1; }
    # Folder paths end up in the WebAssembly (panic locations, and crate hashes through any flag that names them), so
    # the page is built in the same folders on every Mac: a copy of its sources and a Cargo home of its own under
    # /private/tmp. With no flags, the same sources give the same bytes.
    rm -rf /private/tmp/steward-page/src && mkdir -p /private/tmp/steward-page/src/crates
    cp Cargo.toml /private/tmp/steward-page/src/
    rsync -a --exclude target crates/steward-wire crates/steward-web-ui /private/tmp/steward-page/src/crates/
    cd /private/tmp/steward-page/src/crates/steward-web-ui && CARGO_HOME=/private/tmp/steward-page/cargo RUSTFLAGS= trunk build --release --locked
    find crates/steward-web/page -mindepth 1 -delete
    find /private/tmp/steward-page/src/crates/steward-web-ui/target/page -mindepth 1 -maxdepth 1 -type f ! -name '.trunk-lock' -exec cp {} crates/steward-web/page/ \;
    @wasm=crates/steward-web/page/steward-web-ui_bg.wasm; echo "page: $(wc -c < "$wasm" | tr -d ' ') bytes of WebAssembly, $(gzip -9c "$wasm" | wc -c | tr -d ' ') gzipped"

# The page's rules: layers, words, sizes, colours, nothing from outside.
page-rules:
    scripts/page-rules.sh

# The page built again from source must be the page in git, byte for byte: what the helper embeds is what the source says.
page-check: page
    @changed="$(git status --porcelain --untracked-files=all -- crates/steward-web/page)"; if [ -n "$changed" ]; then echo "page-check: crates/steward-web/page differs from git after a build from source:" >&2; echo "$changed" >&2; git --no-pager diff --stat -- crates/steward-web/page >&2; exit 1; fi; echo "page-check: the built page is the one in git"

# Opens the real window with a fake secret and a fake command. Needs a finger or the Mac password.
try-window:
    cargo run -q -p steward-mac --example window

# Opens the window with made-up secrets. Its buttons do nothing but print.
try-secrets:
    cargo run -q -p steward-mac --example secrets
