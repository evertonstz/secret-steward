# Contributing

Issues and pull requests are welcome. For a security problem read [SECURITY.md](SECURITY.md) first. For a larger change open an issue before you write it. Agents follow `AGENTS.md`.

Fork the repository, work on a branch, run `just ci`, and open a pull request with a conventional commit as its title. Some tests need a real Mac.

## Setup
```sh
brew install just jq lefthook cargo-deny actionlint rust   # and Claude Code, for the checks of the plugin
lefthook install   # the gate runs before every push
just ci
```
Xcode or its command line tools are needed for the Swift part.

## Commits and releases
The maintainer works on `main`. `just ci` before every push. Conventional commits: `feat` (minor), `fix` and `perf` (patch), `docs`, `chore`, `test`, `refactor`, `ci`, `build`.

One version for the workspace, the plugin manifest and the formula's tag. Before 1.0.0 a `feat` or a breaking change raises the middle number, a `fix` the last one.

A release, on the maintainer's word:
1. Run the `audit` skill. `just try-window` shows the real window, for whoever wants to look: no release waits for it (D60).
2. Push to `main`. release-please opens or updates a release PR from the conventional commits: the version in `Cargo.toml`, `Cargo.lock`, `plugin/.claude-plugin/plugin.json` and the formula's tag, and the entry in `CHANGELOG.md`. The repository lets Actions open pull requests for this (Settings, Actions, General).
3. Read the PR. CI does not run on it while it is opened with `GITHUB_TOKEN`: run `just ci` on its branch.
4. The maintainer merges it. That tags `vX.Y.Z`.
5. `brew update`, `brew upgrade evertonstz/secret-steward/secret-steward`, then `setup` in a terminal and `/reload-plugins`.

The formula names a tag without `revision:`, because the commit of a tag is not known before tagging.

## Install
As in the [README](README.md#get-started). After `brew upgrade`, run `secret-steward setup` again with the same passphrase. Until then the earlier version keeps working.
