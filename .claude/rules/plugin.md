---
paths: ["plugin/**", "bench/**"]
---
# Plugin rules
- The plugin never holds a value, and starts the helper only at its installed path. No option or environment variable changes that path.
- Data lives in the helper (D63). `$.store` holds only the decision log.
- A check that fails or cannot tell asks or warns; it never lets a command through in silence. With no helper, a command that needs a secret is refused (D56).
- The wrapped command hides the original from Claude Code's own rules, so the plugin checks the original with `$.tool.check` too.
- For `always` secrets findings go to the window with `warn`; no dialog in the chat (D47).
- The prompts in `hooks/lib/judges.ts`, `rules.ts` and `digest.ts` are measured as written. Change one only with a new run of `bench/` recorded in its README.
- Hook tests run against a fake helper: `claude plugin test plugin`.
