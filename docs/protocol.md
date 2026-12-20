# Protocol

How the plugin, the helper program and the helper's agent talk. Protocol number: **1** (`status.protocol`).

- **Plugin to helper**: the plugin starts `/Library/Application Support/secret-steward/bin/secret-steward` (never a PATH lookup), writes one JSON request to stdin of `secret-steward call` and reads one JSON answer from stdout. Exit code 0 whenever an answer was printed.
- **Helper to agent**: the same JSON, one object per line, over a Unix socket. Each side checks that the other is the same signed program, from the same file. The agent starts on demand.

A value never appears in an answer to `call`.

## Shapes

```ts
type Who = 'agent' | 'person'              // agent: Claude asked for it
type Level = 'open' | 'session' | 'always' // no prompt, once per session, always ask
type Rule = { id: number; kind: 'block' | 'ask'; text: string; by: Who; at: number }
type Workspace = { root: string; mainRoot: string | null }
type Grant = { name: string; key: string; kind: 'path' | 'repo'; at: number }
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
| `declined` | The person said no, or closed the window |
| `timeout` | Nobody answered in time |
| `unavailable` | The window could not be shown, or the agent could not start |
| `unsigned` | The installed program is not signed with the user's key; run `secret-steward setup` |
| `unknown_secret` | No secret with that name |
| `not_usable` | The secret is not usable in this workspace |
| `not_allowed` | Claude asked for something only the person may do (a looser change, a grant), or a plain call sets a variable that loads code |
| `program_refused` | The command is not a plain call of a program on the secret's list |
| `invalid` | A field is missing or malformed, or the command's workspace does not match the folder it runs in |
| `internal` | Anything else. Nothing ran |

## `call` operations

Request: `{"op": string, ...fields}`.

| op | Fields | Answer |
|---|---|---|
| `status` | | `version`, `protocol`, `signed`, `update` |
| `list` | | `protocol`, `secrets: Secret[]`, `grants: Grant[]`, `update`. Grants of folders that no longer exist are dropped first |
| `add` | `name, base, description, home, by, level, programs, rules: {kind,text}[], timeoutSec` | `secret`. Blocks while the person types the value, between 10 and 1800 seconds (300 when left out). The helper numbers the rules |
| `set_value` | `name, by, timeoutSec` | `secret`. For a `session` or `always` secret the helper asks for a touch first, and only after it asks for the value. Blocks while the person types the value |
| `edit` | `name, by`, any of `description, level, programs` | `secret` |
| `rule_add` | `name, by, kind, text` | `secret`, `id` |
| `rule_kind` | `name, by, id, kind` | `secret` |
| `rule_remove` | `name, by, id` | `secret` |
| `grant` | `name, by, key, kind` | `secret`. Takes a touch at every level. `by` `agent` is refused with `not_allowed` |
| `revoke` | `name, workspace` | `secret` |
| `remove` | `name` | Takes a touch at every level |
| `warn` | `ticket, warnings: string[]` | Marks the AI checks of that run as done and adds their warnings to the window. At most 5 are shown, 2000 characters in all, each marked as coming from the plugin; a note says when some were left out |
| `lock_add`, `lock_remove` | `name, lock` | `secret`. Takes a touch at every level. This release has one lock, `mac` |
| `mask` | `names, text` | `text`, `complete`. Replaces values with `[secret:NAME]`. `complete` is false when a named secret is locked now, and then `text` is empty |

**`protocol`** is in both answers, because `setup` can replace the helper while a session runs. A plugin that reads a higher number than its own asks for `/reload-plugins`, a lower one for `setup`, and starts nothing new with a secret until then. The number is compared at each `list`, not in `add` or `run`. `list` of a helper before 0.3.0 leaves it out: that is protocol 1.

**`update`** is a newer version, such as `0.2.0`, that Homebrew downloaded and `secret-steward setup` has not installed yet, else null. It comes from a folder that any program of the user can write, so only a version number is passed on. Helpers before 0.2.0 leave it out.

**Looser changes.** A weaker level, a removed or softened rule, a wider program list and a new grant loosen a secret; a removed secret, a new value for a `session` or `always` secret and a changed lock are changes of the same weight. For a secret of any level, `open` included, the helper asks for a touch in its own window before it makes one. It refuses a weaker level, a softer rule, a wider program list and a grant with `not_allowed` when `by` is `agent`. `by` is only what the caller says: the touch is what counts. For a grant that Claude asked for, the plugin asks the person in the chat and then sends `person`; the helper's own window follows. Stricter changes need no touch. The confirmations in the chat stay the plugin's job.

## Running a command

```
'<helper>' run --ticket T --names A,B --root R [--main M] -- '<command>'; ss=$?; cd -- "$('<helper>' cwd T)"; (exit $ss)
```

- `T` is 32 lowercase hex characters, made by the plugin for each call.
- `R` is the workspace's root, without `..`, and must contain the folder the command really runs in, else `invalid`. `M` is the main worktree of its repository; the helper reads that itself from the folder's `.git` (a linked worktree must point back to it) and refuses an `M` that differs with `invalid`. Without `M` it uses what it found.
- `<command>` is the model's command unchanged, single-quoted (`'` becomes `'\''`), so the engine and the person can read it.
- The plugin sends `warn` with the same ticket once its checks are done, also with an empty list. When no check ran it sends nothing, and the window says that the AI checks did not run. A command let through with `/secret run-once` carries the warning "Allowed by the person, not checked."
- Output is streamed with every value, as it is and inside JSON, replaced by `[secret:NAME]`; from 8 bytes on also its base64, hex and URL forms. A value under 4 bytes is not looked for.
- `secret-steward cwd T` prints the folder the command ended in, once, and forgets it. It prints nothing for an unknown ticket.
- Exit code: the command's own. When nothing ran it is 126 and stderr holds `secret-steward: <message>`.

The command runs in the user's shell: `$SHELL` when it is exactly `/bin/zsh`, `/bin/bash` or `/bin/sh`, else `/bin/zsh`; no startup files. Each secret is a shell variable that is not exported. A secret with a program list accepts only a plain call of a listed program; that call runs without a shell and may not set, in front of the program, a variable that loads or runs code (`DYLD_*`, `LD_*`, `PATH`, `BASH_ENV`, `ENV`, `ZDOTDIR`, `SHELL`, `HOME`, `*PAGER`, `EDITOR`, `VISUAL`, `*RC`, `*_COMMAND`, `*_ASKPASS`, `NODE_OPTIONS`, `PYTHON*`, `PERL5*`, `RUBYOPT`, `GIT_*`): that is `not_allowed`. Ordinary ones such as `PGPASSWORD=$X` stay.

## The request text

For every approval the core writes one text. It is what is approved and what runs, and the window shows nothing that is not in it. For a Claude session the window names it only where the answer is good for the whole session. Single-line fields have hidden characters escaped; the command comes last, verbatim. What an approver draws is `Sheet` (`crates/steward-core/src/sheet.rs`), the same for each of them.

```
secret-steward request v1
action: run
secret: GITHUB_TOKEN_x7k2p9
level: always
program: /opt/homebrew/bin/psql
folder: /Users/me/repo
asked-by: Claude Code session 2387
lines: 2
nonce: 8f0c...
expires: 1797541136
warning: From the plugin, not checked by the helper: May break rule 5: "..."
command:
psql "$DB_URL_a1b2c3" -c "select 1"
```

An answer names the SHA-256 of the exact text. It counts once, before `expires`, for that text only. `lines` is the number of lines of the command and must match it. The window shows the count, and shortens runs of more than two blank lines in what it displays; the approved text keeps every byte.
