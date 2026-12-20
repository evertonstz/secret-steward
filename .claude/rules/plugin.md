---
paths: ["plugin/**", "bench/**"]
---
# Plugin rules
- `plugin/hooks/register.ts` only registers hooks. What they do lives in the modules beside it, one job each, with its own state and its own reset. `plugin/hooks/lib/` is pure: no `$`.
- A function that takes `$` and is imported must be a `function` declaration. With an arrow function the whole plugin does not load.
- The plugin never holds a value, and starts the helper only at its installed path. No option or environment variable changes that path. Everything else it reaches is listed in `scripts/plugin-reach.txt`.
- Data lives in the helper (D63). `$.store` holds only the decision log.
- A check that fails or cannot tell asks or warns; it never lets a command through in silence. `warn` tells the helper that the checks ran: send it only when they did, or with what was skipped. A script the judge cannot be shown goes to it as `[not shown]`. A file whose name has no source ending is never opened (it may be a key): the box and a note to the agent name it, the judge does not hear of it (D74). With no helper, a command that needs a secret is refused (D56).
- The wrapped command hides the original from Claude Code's own rules, so the plugin checks the original with `$.tool.check` too. That call runs no `PreToolUse` hook.
- Every tool that runs a shell command has the same guards as Bash, or is refused a secret (`Monitor`).
- For `always` secrets findings go to the window with `warn`; no dialog in the chat (D47).
- A question, a `/secret` command or an answer follows `docs/questions.md`; every option is in `LABELS`, every command in `COMMANDS`.
- What a dialog draws goes through `visible`: hidden characters are shown by number, never removed, and a right-to-left letter in a command or a path too. Mask first, then make visible, then cut.
- A dialog shows its command itself, in its own tree: in colour with Claude Code's `Code` element where it fits (D70), else in the question. Never only in the red box on the call's row: two dialogs can be open, and a row can be gone.
- Claude's request for a new secret is drawn in a box on the call's row until it is answered (D72). The dialog under it names the same secret and counts what the box holds; where no box was drawn it holds the request whole.
- Text that others wrote (a command, a file, a description, a rule) goes into a model's prompt only with its tags neutralised.
- What the plugin refuses, the helper refuses as well, with the same limits: `crates/secret-steward/tests/languages.rs` compares them. The fake helper in the tests says no where the real one does.
- The prompts in `plugin/hooks/lib/judges.ts`, `rules.ts` and `digest.ts` are measured as written; `plugin/tests/prompts.test.ts` holds their hashes. Change one only with a new run of `bench/` recorded in its README, then change the hash.
- Hook tests run against a fake helper: `claude plugin test plugin`. One file per topic, the shared setup in `plugin/tests/world.ts`.
