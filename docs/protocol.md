# Protocol

How a client (the plugin), the helper program, its agent and the checkers talk. Protocol number: **2** (`status.protocol`).

- **Plugin to helper**: the plugin starts `/Library/Application Support/secret-steward/bin/secret-steward` (never a PATH lookup), writes one JSON request to stdin of `secret-steward call` and reads one JSON answer from stdout. Exit code 0 whenever an answer was printed.
- **Helper to agent**: the same JSON, one object per line, over a Unix socket. Each side checks that the other is the same signed program, from the same file. The agent starts on demand.

A value never appears in an answer to `call`. A client asks the person nothing: every operation that needs a yes opens the helper's window and answers when the person did. That takes at most nine minutes, and longer when other questions stand in line before it.

## Shapes

```ts
type Who = 'agent' | 'person'              // agent: Claude asked for it
type Level = 'open' | 'session' | 'always' // no prompt, once per session, always ask
type Rule = { id: number; kind: 'block' | 'ask'; text: string; by: Who; at: number }
type Workspace = { root: string; mainRoot: string | null }
type Grant = { name: string; key: string; kind: 'path' | 'repo'; at: number }
type Checkers = { jev: boolean; programs: { name: string; path: string; isTrusted: boolean }[] }
type Secret = {
  name: string; base: string; description: string; home: string; createdAt: number
  by: Who; describedBy: Who; level: Level
  rules: Rule[]        // [] when none
  programs: string[]   // [] means any program
  locks: string[]      // ['mac'] in this release
}
```

Answer: `{"ok":true, ...}` or `{"ok":false,"error":Code,"message":string}`. `message` is one plain sentence that can be shown to the person and the model.

| Code | Meaning |
|---|---|
| `declined` | The person said no, or closed the window. `message` quotes what they wrote for Claude; for a command of a Claude session it goes on with the description, level, programs and rules of each secret |
| `timeout` | Nobody answered in time |
| `unavailable` | The window could not be shown, or the agent could not start |
| `unsigned` | The installed program is not signed with the user's key; run `secret-steward setup` |
| `unknown_secret` | No secret with that name |
| `not_usable` | The secret is not usable in this workspace |
| `not_allowed` | Claude asked for something only the person may do (a looser change, the log), or a plain call sets a variable that loads code |
| `program_refused` | The command is not a plain call of a program on the secret's list |
| `refused` | The checks found that the command breaks a block rule, or, with Jev in use, that it sends the value to an unrelated host. `message` says what to change |
| `invalid` | A field is missing or malformed, or the command's workspace does not match the folder it runs in |
| `internal` | Anything else. Nothing ran |

## `call` operations

Request: `{"op": string, ...fields}`.

| op | Fields | Answer |
|---|---|---|
| `status` | | `version`, `protocol`, `signed`, `update` |
| `list` | | `protocol`, `secrets: Secret[]`, `grants: Grant[]`, `update`. Grants of folders that no longer exist are dropped first |
| `window` | | Opens the window with the secrets, and answers at once |
| `add` | `base, description, home, by`, any of `level, programs, rules: {kind,text}[]` | `secret`. The helper makes the name and numbers the rules; the person chooses the level and which rules to keep, and types the value |
| `edit` | `name, by`, any of `description, level, programs, newValue: true` | `secret`. One question for all of it |
| `rule_add` | `name, by, kind, text` | `secret`, `id` |
| `rule_kind` | `name, by, id, kind` | `secret` |
| `rule_remove` | `name, by, id` | `secret` |
| `allow` | `name, by, workspace`, any of `only: 'path' \| 'repo'` | `secret`, `kind`. Without `only` the person chooses |
| `stop_allowing` | `name, by, workspace` | `stopped`: false when nothing reached there |
| `remove` | `name, by` | |
| `run_once` | | Lets the last refused command of this session run one time, within ten minutes |
| `checkers` | | `checkers: Checkers` |
| `jev_key` | | `checkers`. The person types the key |
| `checker_add` | `name, path` | `checkers` |
| `checker_trust` | `name` | `checkers`. Trust is for the file as it is now: `isTrusted` is false once the file changed |
| `checker_remove` | `name` | `checkers`. `jev` removes the key |
| `log` | | `log`: the last commands, at most 200, each with its `outcome`: `ran`, `approved`, `refused`, `stopped` or `allowed_once`. Refused with `not_allowed` for a Claude Code session |
| `lock_add`, `lock_remove` | `name, lock` | `secret`. This release has one lock, `mac` |
| `page` | `new?` | `url`, `place`, `passkeys`: a new link to the localhost page, which starts if it does not run. The plugin opens it and never shows it. While a paired tab has the page open and `new` is not set: `watched: true`, `place`, `passkeys` and no link |
| `place` | `place: 'mac' \| 'page'` | `place`, `changed`. The page first needs a passkey; a question it cannot answer still goes to the Mac window |
| `page_passkeys_remove` | | `removed`: false when there was none |

**`protocol`** is in both answers, because `setup` can replace the helper while a session runs. A plugin that reads a higher number than its own asks for `/reload-plugins`, a lower one for `setup`, and starts nothing new with a secret until then. The number is compared at each `list`, not in `add` or `run`. `list` of a helper before 0.3.0 leaves it out: that is protocol 1.

**`update`** is a newer version, such as `0.2.0`, that Homebrew downloaded and `secret-steward setup` has not installed yet, else null. It comes from a folder that any program of the user can write, so only a version number is passed on. Helpers before 0.2.0 leave it out.

**`changed`** is in the answers of `edit`, `rule_kind`, `allow`, `checker_trust`, `lock_add` and `lock_remove`. False: it was like that already, and nobody was asked. An answer without it means true. `allow` without `only`, for a secret that works there already, is such a case; for all worktrees the request must name `repo`.

**What a yes needs.** Nothing that a client sends says it. The core maps the effect of each question: a click where nothing gets less protected, a touch where a change opens, weakens or cannot be undone. `by` is only what the caller says; with `agent` the helper refuses a looser change with `not_allowed` before it asks.

## The localhost page

The page speaks HTTP on `127.0.0.1` and a port the system picks at each start, kept until the Mac sleeps, version 1 (`/v1/`, and `v: 1` in every message), with the types of `steward-wire`. Every `/v1/` request carries the link's key in `x-steward-token` (the event stream, which cannot send a header, in `?t=`). The key comes in the link after `#`, which a browser never sends. Host must be a loopback name with any port (a Rex forward comes on another one), Origin must be `http://<Host>`, and a link works only from the first origin that used it.

| Path | Body | Answer |
|---|---|---|
| `GET /v1/events?t=` | | Server-sent events: `hello` with the open questions, then `asked` and `gone` |
| `POST /v1/passkey/start` | | `challenge, rpId, userId`, to make a passkey |
| `POST /v1/passkey` | `credId, publicKey, clientData` | 204 once the person typed the Mac's code here and allowed it with a touch at the Mac, else 403 |
| `POST /v1/passkey/code` | `credId` of the passkey this tab made, and `code`: what the person typed from the Mac window while it asks. It counts for that passkey only | 204 |
| `POST /v1/pair/start` | `tabKey`: the tab's P-256 public key, which never leaves the browser's memory | `challenge, rpId, credIds` |
| `POST /v1/pair` | the passkey's `credId, authenticatorData, clientData, signature` | 204 once the tab is paired |
| `GET /v1/pair/state` | | `paired, passkeys` |
| `POST /v1/answers` | `id, yes`. A yes carries `sig`, the tab key's signature over `steward-yes/v1\0`, the request's hash and the JSON of its `picks` and `ticks`. A no may carry `words`, which count only with a `sig` over `steward-no/v1\0`, the hash and the words | `taken`, `unknown` or `tooWeak`. A yes from a tab that is not paired, or with a wrong signature, is `unknown` and counts as no; unsigned words are dropped and the no still counts |

## Running a command

```
'<helper>' run --ticket T --names A,B --root R [--main M] -- '<command>'; ss=$?; cd -- "$('<helper>' cwd T)"; (exit $ss)
```

- `T` is 32 lowercase hex characters, made by the plugin for each call.
- `R` is the workspace's root, without `..`, and must contain the folder the command really runs in, else `invalid`. `M` is the main worktree of its repository; the helper reads that itself from the folder's `.git` (a linked worktree must point back to it) and refuses an `M` that differs with `invalid`. Without `M` it uses what it found.
- `<command>` is the model's command unchanged, single-quoted (`'` becomes `'\''`), so the engine and the person can read it.
- The helper checks the command itself, whoever sent it, before any value opens. A client has no say in that.
- Output is streamed with every value, as it is and inside JSON, replaced by `[secret:NAME]`; from 8 bytes on also its base64, hex and URL forms. A value under 4 bytes is not looked for.
- `secret-steward cwd T` prints the folder the command ended in, once, and forgets it. It prints nothing for an unknown ticket.
- Once for each Claude session, stderr begins with `secret-steward: note: <text>` when a script of the command has no ending and was not read (D74).
- Exit code: the command's own. When nothing ran it is 126 and stderr holds `secret-steward: <message>`.

The command runs in the user's shell: `$SHELL` when it is exactly `/bin/zsh`, `/bin/bash` or `/bin/sh`, else `/bin/zsh`; no startup files. Each secret is a shell variable that is not exported. A secret with a program list accepts only a plain call of a listed program; that call runs without a shell and may not set, in front of the program, a variable that loads or runs code (`DYLD_*`, `LD_*`, `PATH`, `BASH_ENV`, `ENV`, `ZDOTDIR`, `SHELL`, `HOME`, `*PAGER`, `EDITOR`, `VISUAL`, `*RC`, `*_COMMAND`, `*_ASKPASS`, `NODE_OPTIONS`, `PYTHON*`, `PERL5*`, `RUBYOPT`, `GIT_*`): that is `not_allowed`. Ordinary ones such as `PGPASSWORD=$X` stay.

## The request text
For every question the core writes one text: JSON with `v` (2), a `nonce`, the time it `expires` and the `question`. It is what is approved and what runs. The question holds its effect, how long a yes lasts, the facts, what was found, the command verbatim, the parts to fill in and the two answers. A place that does not know a field or a part refuses the whole text. What a place draws is `Sheet` (`crates/steward-core/src/sheet.rs`), the same for each of them; it draws hidden characters by number.

```json
{ "v": 2, "nonce": "8f0c...", "expires": 1797541136,
  "question": { "kind": "run", "effect": "opens", "title": "Run this command with DB_URL_a1b2c3?", "command": "psql ...",
                "findings": [{ "tone": "bad", "label": "May break", "text": "rule 1 (block): No writes." }], "parts": [], "no": "Don't run it", "yes": "Run it once" } }
```

An answer names the SHA-256 of the exact text. It counts once, before `expires`, for that text only.

## Checkers
The helper starts `steward-checker`, which lies beside it, once for each request: `{"plan": ...}` asks which scripts a command runs, `{"ask": ...}` asks one checker. A built-in checker is a layer-1 checker (Jev) or an LLM checker (Claude), asked in the order `ARCHITECTURE.md` gives: layer 1 first, the LLM only about what layer 1 is not sure of, and about everything without it. That program has no access to the store and is not signed like the helper. It gets the request on stdin and prints a reply. A plan that takes more than three seconds counts as a command nobody could read. When a plan names a task runner's recipe file (`package.json`, `Makefile`, `justfile`, `Taskfile.yml` and their other spellings, `steward_check::files::is_recipe_path`), the helper looks at each one once and asks again, with `"recipes": {path: {"text": masked} | "unread" | "absent"}` beside the command; the new plan holds what the recipe's target runs. A name that is not there is `absent`, and the runner's next name counts; one that is there but cannot be read stops there and is named; the same file under a second name gets the first one's answer. A recipe that runs another runner names a new recipe: the helper asks at most three more times, and then says that something was not read. Recipe files are counted apart from scripts, up to 4 of each. An outside checker (`/secret checker add`) is started by it with no argument, an empty environment but `HOME` and `PATH`, and 20 seconds. It reads one case on stdin:

```json
{ "v": 1, "command": "psql -f q.sql",
  "secrets": [{ "name": "DB_URL_a1b2c3", "service": "the PostgreSQL database" }],
  "rules": [{ "key": "rule_1", "secret": "DB_URL_a1b2c3", "id": 1, "kind": "block", "text": "No writes." }],
  "files": [{ "path": "/work/q.sql", "text": "select 1;" }] }
```

and prints one answer, with exit code 0:

```json
{ "leak": "fine", "rules": { "rule_1": "bad" }, "why": "It updates a table." }
```

`leak` and each rule are `fine`, `bad` or `unsure`. One that is left out counts as `unsure`. A file that is not shown has a text that begins with `[not shown`. Anything else, an error or a late answer makes the window ask. An outside checker never refuses a command; a trusted one can clear what the built-in checks are not sure about, not what they call bad.
