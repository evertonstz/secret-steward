---
name: develop
description: >
  The required loop for every code change in the secret-steward repo: plan, test first, the gate, a security check, review,
  commit. Load it before editing or committing anything under `crates/`, `plugin/`, `Formula/`, `scripts/`, `justfile`,
  `architecture.toml` or `.github/`, also for a one-line fix and when a subagent did the edit. Not for docs-only edits.
---
# Develop

1. **Plan.** Name the part each piece belongs to (`ARCHITECTURE.md`) and the decision behind it, cited `(Dn)` from the maintainer's list. A change to `architecture.toml` or to what is protected (`docs/threat-model.md`) goes to the maintainer first. Does the plugin see a difference? Then `docs/protocol.md` changes in the same commit, and the number rises if it breaks.
2. **Test first.** Write the failing test at the highest place that shows the behaviour: `crates/secret-steward/tests/program.rs` for what runs, the shared tests for a plug, `plugin/tests/flow.test.ts` for the plugin. Include the "no" outcomes. See it fail, then write the code.
3. **The gate.** `just ci`. Fix what fails; never skip, loosen or delete a check to get through.
4. **Security check.** For a change in the core, a plug, the agent, setup or the plugin's command handling: run the `security-reviewer` agent on the diff, in a fresh context. Verify each finding in the code, fix the real ones, run the gate again.
5. **Review.** Read the diff once for correctness and once for what can go: code, options and comments nobody needs.
6. **Commit.** Files staged by name, conventional commit, no iteration history. A release goes through release-please.

Workers you start do not commit, push, use `gh` or write to the vault, and never name a real secret.
