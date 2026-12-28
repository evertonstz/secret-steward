# secret-steward

Keeps secrets that Claude Code can use but not read. A signed Mac program (Rust, with a small Swift part) stores them, checks the command, asks the person in its own window, runs it and masks the output. A Claude Code plugin is its thin client. Public repository, MIT.

## Never broken
1. The core touches no files, network, clock or screen.
2. Plugs never use each other. `architecture.toml` says what may use what; `just layers` checks it. Changing that file needs the maintainer's OK: ask first.
3. Only the core creates an `Approval`. It counts once a lock opened with it, for a change as much as for a run.
4. What is shown is what runs: one fixed request text, hidden characters made visible, read from left to right.
5. An approval works once, for one secret, for a short time.
6. Any error means no. There is no fallback to weaker storage (D56).
7. A transport is never trusted. Neither is the caller's environment: `HOME`, `PATH` or a temporary folder never decide where secrets or trusted files are.
8. A value is never printed, logged, stored in the clear or put in an argument list. Tests look for a known fake value.
9. The AI checks warn or block. They never approve.
10. Unsafe code lives in `steward-mac` only.

Each has a check; `ARCHITECTURE.md` says which. A failing check is never skipped, weakened or worked around. A check that did not run says so: silence never means "fine".

## Map
- `crates/`: the program's parts, listed in `ARCHITECTURE.md`.
- `plugin/`: the Claude Code plugin. Rules: `.claude/rules/plugin.md`.
- `scripts/`: the checks of the gate that are not tests.
- `plugin/guide/guide.md`: how the program works for the person who uses it. The only source for that; it ships with the plugin.
- `docs/questions.md`: how to ask, answer and name things. Every question is a function in `crates/steward-core/src/asks.rs`. Read it before you add or change a question, a `/secret` command or an answer.
- `docs/protocol.md`: how plugin, program, agent and checkers talk, and the request text. `docs/threat-model.md`: what is protected and what is not. `SECURITY.md`: how the project is kept secure, and how to report a problem.
- `bench/`: benchmark of the AI checks. It costs money; never part of the gate.
- `Formula/`: the Homebrew formula. `CONTRIBUTING.md`: setup, releases, installing.

## Never reinvent the wheel
Before you write a parser, a format, a protocol, a cipher, a matcher or anything else that others have solved, look for a maintained library and try it on our own data. Write your own only when none fits, and say which ones you tried and why in the commit and beside the code. This holds for code that exists too: when you work on such a part, ask again. What is ours is the policy: who may do what, and what the person is asked.

## Work
- Load the `develop` skill before the first edit, also for one line. Adding an approver, transport or lock: the `add-plug` skill. Before a release: the `audit` skill.
- `just ci` is the gate and must pass before every push; `lefthook install` makes git run it. `just --list` shows the rest.
- Work and commit on `main`. Conventional commits; scopes: `core`, `store`, `run`, `mac`, `cli`, `plugin`, `testkit`, `formula`, `docs`, `ci`. Never `--no-verify`, never force-push `main`.
- A breaking change to `docs/protocol.md` raises the protocol number on both sides in one commit.
- Anything that changes what a person sees, types or chooses changes `plugin/guide/guide.md` in the same commit. A test compares the guide with the commands, options, levels, tools and limits; the commit hook asks for it on each `feat` and `fix`. When nothing changes for people, the message says so: `Guide: <why>`.
- A change to what is protected, or to how the project is guarded (checks, CI, supply chain, setup, signing, sealing, masking), changes `docs/threat-model.md` or `SECURITY.md` in the same commit. The commit hook asks for it on the paths that guard the project; when no promise or practice changes, the message says so: `Security: <why>`.
- A change to a check (a prompt, an example, a limit, the combining) is generic. It names a pattern: a way of starting a program, a kind of rule, a kind of output. It never names a command, tool, service or row from a bench set, and it is measured on the held-out sets nobody tuned it on. A change that only fixes the rows that failed is not a fix.
- Comments carry invariants and reasons, not narration.

## Secrets and privacy
- Tests and examples use made-up values only. Never read, list or name a real stored secret.
- Running the installed program against the real store is the maintainer's to do. `just try-window` uses a made-up key.
- No personal names, employer or client data, or private notes in the repository, except the maintainer's name in package metadata.

## Decisions
Cited as `(Dn)`. The numbers belong to the maintainer's own notes, which are not public. Every sentence has to make sense without them. Never invent one: a contributor who has no number leaves it out.
