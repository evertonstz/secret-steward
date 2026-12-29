# Security

## Report a problem

Please do not report a security problem in a public issue. Use [a private report](https://github.com/evertonstz/secret-steward/security/advisories/new) on GitHub.

Say what an attacker needs, what they gain, and how to see it, with made-up values: never send a real secret. One person maintains this in their spare time, so an answer can take some days.

Only the newest release gets fixes. What is known and accepted is in the [threat model](docs/threat-model.md); a way around one of its promises is what matters most.

## How the project is kept secure

This page says how the project is built and released. What the program protects against, and what it does not, is in the [threat model](docs/threat-model.md). Both change in the same commit as the code they describe: the commit hook refuses a change to the checks, CI, supply chain, setup, signing, sealing or masking that changes neither, unless its message says why (`Security: <reason>`).

### Rules with a check each
- Ten rules can never be broken ([AGENTS.md](AGENTS.md), "Never broken"). Each has a check that fails when the rule is broken; [ARCHITECTURE.md](ARCHITECTURE.md) says which.
- `just ci` is the gate. A git hook runs it before every push, and GitHub runs the same checks after. A failing check is never skipped, weakened or worked around, and a check that did not run says so.
- A new or changed check counts only after the rule was broken on purpose and the check failed for that reason.
- Unsafe Rust is forbidden everywhere but the part that talks to macOS (`steward-mac`).
- Tests use made-up values only, never a real secret or the installed program.

### Review
- Every change to the core, a plug, the agent, setup or the plugin's command handling gets a security review in a fresh context, against the rules and the threat model, before it is committed (`.claude/agents/security-reviewer.md`).
- Before every release, an audit covers the whole repository, not one change: one topic at a time, the checks tested by breaking each rule in a copy, and the docs compared with the code (`.claude/skills/audit/SKILL.md`).
- The AI checks are measured on a benchmark before a prompt or a limit changes, and a test holds the prompts as measured ([bench/README.md](bench/README.md)).

### Dependencies and supply chain
- A maintained library is preferred to code of our own for parsing, formats, protocols, ciphers and matching. Every new dependency needs the maintainer's yes in `architecture.toml`, which also says which part may use what.
- `cargo deny` checks every build, the page's own dependencies too (`crates/steward-web-ui/deny.toml`, which allows what Leptos needs besides, each with its reason): known advisories and yanked crates fail it, crates come only from crates.io, and licences are on a list. An advisory that is accepted says why in `deny.toml`.
- The localhost page is WebAssembly, which Homebrew cannot build on your Mac. The built page is committed in `crates/steward-web/page/`, and CI builds it again from its source with pinned tools and fails if a single byte differs (`just page-check`), so what the helper embeds is what the source says. Trunk itself is pinned by its hash; the wasm-bindgen and wasm-opt it fetches, and `just` from the runner's packages, are pinned by version only or not at all: the byte-for-byte check is what holds them to the source.
- GitHub Actions are pinned to a full commit, and CI reads the repository only. Dependabot proposes updates weekly, at least 3 days after their release.
- A release is cut by release-please from the commits, read and gated by the maintainer, and installed through the maintainer's Homebrew tap ([CONTRIBUTING.md](CONTRIBUTING.md)). `secret-steward setup` signs the program on your Mac with a key made from your passphrase. That key is what macOS checks before it gives a program your secrets, so the protection is only as strong as the passphrase: setup refuses one under 16 characters and makes the key slowly (Argon2id), and the threat model says what a weak or seen one gives away.

### Work on the repository
- No commit skips the git hooks and nothing is force-pushed to `main`. For Claude Code sessions a hook refuses both (`.claude/hooks/guard-git.sh`), and `just ci` tests that hook.
- No personal, employer or client data goes into the repository.
