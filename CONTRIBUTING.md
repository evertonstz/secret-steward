# Contributing

Private repository. Agents follow `AGENTS.md`.

## Setup
```sh
brew install just lefthook cargo-deny actionlint rust
lefthook install   # the gate runs before every push
just ci
```
Xcode or its command line tools are needed for the Swift part.

## Commits and releases
Work on `main`. `just ci` before every push. Conventional commits: `feat` (minor), `fix` and `perf` (patch), `docs`, `chore`, `test`, `refactor`, `ci`, `build`.

One version for the workspace, the plugin manifest and the formula's tag. Before 1.0.0 a `feat` or a breaking change raises the middle number, a `fix` the last one.

release-please is set up to open a release PR, but this repository does not let Actions open one, so its job fails and a release is made by hand, on the maintainer's word:
1. Run the `audit` skill and `just try-window`.
2. Set the version in `Cargo.toml` (then `cargo update -w`), `plugin/.claude-plugin/plugin.json`, the tag in `Formula/secret-steward.rb` and `.release-please-manifest.json`. Write the entry in `CHANGELOG.md`.
3. `just ci`, commit as `chore: release X.Y.Z`, push, and wait for CI.
4. Tag that commit `vX.Y.Z` and push the tag.

The formula names a tag without `revision:`, because the commit of a tag is not known before tagging.

## Install
Needs GitHub SSH access.
```sh
brew tap evertonstz/secret-steward git@github.com:evertonstz/secret-steward.git
brew trust --formula evertonstz/secret-steward/secret-steward
brew install evertonstz/secret-steward/secret-steward
secret-steward setup
```
After `brew upgrade`, run `secret-steward setup` again with the same passphrase. Until then the earlier version keeps working.
