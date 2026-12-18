# Contributing

Private repository. Agents follow `AGENTS.md`.

## Setup
```sh
brew install just lefthook cargo-deny actionlint rust
lefthook install
just ci
```
Xcode or its command line tools are needed for the Swift part.

## Commits and releases
Work on `main`. `just ci` before every push. Conventional commits: `feat` (minor), `fix` and `perf` (patch), `docs`, `chore`, `test`, `refactor`, `ci`, `build`.

One version for the workspace, the plugin manifest and the formula's tag. release-please opens a release PR; the maintainer merges it, which tags `vX.Y.Z`. CI runs on that PR only with a `RELEASE_PLEASE_TOKEN` secret (a personal token); without it, check the gate by hand.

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
