---
name: audit
description: >
  A full check of secret-steward, not of one change: security, broken architecture rules, checks that no longer check, drift
  between docs and code, and code that can go. Load it before a release, or when the maintainer asks for an audit or a
  review of the whole repository. For one change the `develop` loop is enough.
---
# Audit

Read-only until the maintainer has seen the findings.

1. **Baseline.** `just ci` on a clean tree. Findings from a broken state are worth nothing.
2. **Split by topic**, one fresh agent each, at the same time. A topic is small enough to finish: an agent with a whole crate and every question gives up early or skims. `security-reviewer` for the first six.
   - The yes: requests, approvals, locks, sessions, and what happens on no, timeout and error (`steward-core`).
   - The store and the caller: Keychain, socket, workspace, environment (`steward-store`, `agent`, `client`, `workspace`, `host`).
   - The run: plain calls, the shell, masking (`steward-run`, `plain`, `mask`).
   - The window: what is drawn, covered, armed and focused (`steward-mac`).
   - Setup and the supply chain: signing, root, `Formula/`, CI, git hooks.
   - The plugin: parsing, wrapping, texts, other tools than Bash.
   - The checks: plant a violation of each rule in a copy and see whether its check fails, for the right reason. A check that passes is a finding.
   - Drift: each sentence of the docs, rules and skills against the code. `plugin/guide/guide.md` first: people and Claude act on it. Then `docs/threat-model.md` and `SECURITY.md`: a limit or a practice they do not name, or one that no longer holds, is a finding.
   - What can go: dead code, copies, files with several jobs. Two agents: Rust and Swift, plugin.
3. **Tell each agent** what it may not do (edit, commit, start the installed helper, open a window, touch the Keychain, pay for model calls), that probes go in a scratch folder, and to say for each finding whether it was run or read. An agent that was stopped or ran out has not checked its topic: say so, never count it as clean.
4. **Verify** each finding in the code yourself before you report it. Drop what the threat model already concedes.
5. **Report** to the maintainer: what must be fixed before the release, what can wait, what was not covered. For every finding ask which check, rule or skill line would have stopped it, and propose that too.
6. **Fix** what was approved through `develop`, the checks first: they guard the fixes.
