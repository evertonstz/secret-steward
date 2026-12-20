---
paths: ["plugin/**", "bench/**"]
---
# Plugin rules
- `plugin/hooks/register.ts` only registers hooks. What they do lives in the modules beside it, one job each, with its own state and its own reset. `plugin/hooks/lib/` is pure: no `$`.
- A function that takes `$` and is imported must be a `function` declaration. With an arrow function the whole plugin does not load.
- The plugin never holds a value, and starts the helper only at its installed path. No option or environment variable changes that path. Everything else it reaches is listed in `scripts/plugin-reach.txt`.
- It is a thin client (D77). It asks the person nothing, judges no command and keeps no data: questions, checks, log and secrets live in the helper. `flow.test.ts` fails when it asks something.
- With no helper, a command that needs a secret is refused (D56). A guard that fails asks.
- The wrapped command hides the original from Claude Code's own rules, so the plugin asks them about the original with `$.tool.check`. That call runs no `PreToolUse` hook.
- Every tool that runs a shell command has the same guards as Bash, or is refused a secret (`Monitor`).
- The helper starts a Claude Code of its own to check commands, and this plugin loads there too. What speaks on its own (session start, the prompt, notes) does nothing then (`isChecking`); the guards stay on.
- A change is one request to the helper, and the answer is worded for whoever asked. A question, a `/secret` command or an answer follows `docs/questions.md`; every command is in `COMMANDS`.
- What the plugin refuses, the helper refuses as well, with the same limits: `crates/secret-steward/tests/languages.rs` compares them. The fake helper in the tests says no where the real one does.
- Hook tests run against a fake helper: `claude plugin test plugin`. The shared setup is in `plugin/tests/world.ts`.
