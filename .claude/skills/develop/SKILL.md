---
name: develop
description: >
  The required loop for every code change in the secret-steward repo: plan, test first, the gate, a security check, review,
  commit. Load it before editing or committing anything under `crates/`, `plugin/`, `Formula/`, `scripts/`, `justfile`,
  `architecture.toml` or `.github/`, also for a one-line fix and when a subagent did the edit. Not for docs-only edits.
---
# Develop

1. **Plan.** Name the part each piece belongs to (`ARCHITECTURE.md`) and the decision behind it, cited `(Dn)` from the maintainer's list. A change to `architecture.toml` or to what is protected (`docs/threat-model.md`) goes to the maintainer first. Does the plugin see a difference? Then `docs/protocol.md` changes in the same commit, and the number rises if it breaks.
   - **Is this wheel invented already?** Search for a library before you design a part that reads, writes, matches or encrypts something. Compare the candidates: licence, last release, users, unsafe code, what it pulls in. Try the best one in a scratch folder on our own data, hostile input included. Report the result with links before you write your own.
2. **Test first.** Write the failing test at the highest place that shows the behaviour: `crates/secret-steward/tests/program.rs` for what runs, the shared tests for a plug, the file of that topic in `plugin/tests/` for the plugin. Include the "no" outcomes. A question, a `/secret` command or an answer follows `docs/questions.md`. See it fail for the reason you expect, then write the code. A new or changed guard (a check, a lint, a test that forbids something) counts only after you broke the rule on purpose, in a copy, and read why it failed: a compile error is not a catch.
3. **The gate.** `just ci` (`just test-program` for the process tests alone: they run a fake helper that a plain `cargo test --test` does not rebuild). Fix what fails; never skip, loosen or delete a check to get through.
4. **Security check.** For a change in the core, a plug, the agent, setup or the plugin's command handling: run the `security-reviewer` agent on the diff, in a fresh context, one topic per agent when the diff is large. Verify each finding in the code, fix the real ones, run the gate again.
5. **Review.** Read the diff once for correctness and once for what can go: code, options and comments nobody needs. Then the docs: does the threat model, `SECURITY.md`, the protocol, `ARCHITECTURE.md` or a rule still say what the code does? A new limit goes into the threat model, a new or changed practice (a check, a review, a CI or release step, a dependency rule) into `SECURITY.md`. After a change to a window, look at a picture of it, and ask the maintainer to try `just try-window`.
6. **Guide.** Read the part of `plugin/guide/guide.md` about what you changed, as a person who has never seen the code. Bring its how-to, its "When something stops" table and its reference up to date. The test finds a missing command or option, not a sentence that is no longer true.
7. **Commit.** Files staged by name, conventional commit, no iteration history. A release is made only on the maintainer's word, as `CONTRIBUTING.md` says.

Workers you start do not commit, push, use `gh` or write to the maintainer's notes, and never name a real secret.
