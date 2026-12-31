# Architecture

One pure core holds every rule. Where the person is asked (a place, D81), how bytes travel, what opens a secret and what checks a command (D77, D79) are plugs around it (D50).

## Parts
`architecture.toml` is the only list of which part may use which, our own and other crates. `crates/secret-steward/tests/architecture.rs` checks it against the real dependencies and the sources.

| Part | Job |
|---|---|
| `steward-core` | Every question and what its yes needs (`question`, `asks`), the request text, what a place shows of it (`Sheet`), approvals, sealing, sessions, plain calls, masking, and `Service`, which decides what runs |
| `steward-check` | The two kinds of checker and their order (`layers.rs`), what each provider is asked, which scripts it is shown, and what the answers come to. Pure |
| `steward-checker` | The program that finds the scripts of a command (`brush-parser` reads the shell text, D102), and what a task runner's recipe file runs (`recipe.rs`) and asks one checker: it reads text that others wrote, uses the network and starts other programs. It never decides |
| `steward-store` | One item in the login Keychain that only this signed program can read |
| `steward-run` | Runs the command in a shell, or a plain call without one, and streams masked output |
| `steward-paint` | The colours of a command (D70), the same spans for every place; each place picks its own colour per kind |
| `steward-wire` | The versioned messages every place shares (D145). Plain types; the page's WebAssembly uses them too |
| `steward-web` | The localhost page as a place (D142-D152): a small HTTP server on `127.0.0.1` with its guards, the embedded page, pairing a tab with a passkey, and checking each yes against the tab's key. Gives no more than a click |
| `steward-web-ui` | The page itself, in Rust compiled to WebAssembly (Leptos). Built apart (`just page`); the result is committed in `steward-web/page/` and CI rebuilds it byte for byte |
| `steward-mac` | The window that asks and its colours, the window with the secrets, the Secure Enclave lock, signature checks. Swift in its `swift/` folder |
| `secret-steward` | Command line, background agent and setup. The only place parts are connected |
| `steward-testkit` | Fakes and the shared tests. Never shipped |

## Places follow the levels (D153)
A secret's level says what a yes needs, and every place keeps to that, whatever it is: the Mac window, the page, a phone.

| What the question needs | Comes from | A place gives it with |
|---|---|---|
| A touch | An `always ask` secret, a `once per session` one that is locked, or a change that weakens a limit | A lock's own proof: Touch ID or the Mac password today, a passkey lock later. Never a click, whatever the place |
| A click | A `no prompt` secret, an open one, or a change that weakens nothing | A press that the place itself checked: a hardware click in the Mac window, a tap in a page tab that a passkey paired, signed for this request and its choices |

- **A place says the strongest yes it can give** (`Approver::strongest`), and the core never offers it a question that needs more. A new place does not invent a third kind of yes, or a yes stronger than its proof.
- **A click is the same in every place.** A program with the Accessibility permission can click in the Mac window and tap on the page (threat model); that is why a click only ever covers what weakens nothing.
- **A link, a socket or a transport is never a yes.** Whoever can reach a place can see its questions and say no; a yes needs what the table says.
- **A value is typed at this Mac.** A question that takes one never goes to another place.
- **What adds a way in needs a touch at a place that already has one** (D149): a passkey for the page, a lock, a checker's trust.

## Processes
- **The command** (`secret-steward call`, `run`, `cwd`) lives for one request. The plugin or Claude's Bash starts it.
- **The agent** (`secret-steward agent`) starts on demand, one per user. It alone reads the store, shows windows and holds open values. It ends after ten idle minutes with nothing open, and never while the localhost page runs, which is until the Mac sleeps.
- They talk over a Unix socket in `~/Library/Application Support/secret-steward`, with the home folder from the system's user database, never `HOME`. Each checks, from the socket's audit token, that the other is the same signed program, from the same file, before a byte is sent or read.
- **The checking program** (`steward-checker`) lives for one request. The agent starts it from its own folder, with no environment, and ends it when it is late: one hostile line can keep a parser busy for ever.
- A Claude Code session is the nearest process above the command that carries Anthropic's signature, with its start time.

## One protected run
1. The plugin wraps the command. Any other caller may send one too.
2. `run` sends the command to the agent. The service checks the folder and the program list.
3. The agent masks the command, lets the checking program find the scripts it runs (for a task runner, it reads and masks the recipe file and asks again, at most three more times), reads and masks those, and asks the checkers (`looking.rs`) in the order of the two kinds below, with the outside checkers beside them. `steward_check::decide` combines the answers: clear, ask with findings, or refuse.
4. The core writes one question with what was found. The place shows it and answers with the text's hash and a proof.
5. The core checks the answer and makes an approval. The lock uses it up and opens one key; the key opens one value.
6. The command process gets the approved text's command and the value, runs it and masks the output. The command goes into the sealed log.

A `session` secret that is open and an `open` one skip 4 and 5 when nothing was found; with a finding they ask for a click.

A change goes the same way. Its question says what a yes does, and one table in the core says what that needs (D80): a click, or a touch. Where a touch opens no value, the lock opens a fresh key instead: a yes that only says yes, as a transport could forge it, changes nothing.

## Checkers: two kinds
A checker is one of two kinds, each a contract in `crates/steward-check/src/layers.rs` (D117). A provider implements the contract of its kind; the order and what the answers come to are written there once, and no provider changes them.

| Kind | Contract | What it is | When it is asked | What it settles | Today |
|---|---|---|---|---|---|
| Layer 1 | `FirstLayer` | Fast, cheap, gives a probability for each question, with limits measured on `bench/` | First, once, about everything, when the person set one up | What its limits say it is sure of, kept or broken, refusals included (`settle`) | Jev |
| LLM | `Llm` | A language model answering in words, one topic at a time | Only about what layer 1 is not sure of (`fallback`); about everything without layer 1 or when it failed. Always on | What it was asked. When layer 1 failed, a break only it sees asks | Claude Haiku |

- A question layer 1 leaves out counts as not sure. A failure, or a number that is no probability, is no answer at all: the LLM checks everything. Neither is ever fine.
- One provider of each kind is asked. The job names the kind and the provider (`job::Checker`); the transport is the checking program's (`steward-checker/src/ask.rs`).
- An outside checker of the person's own is neither kind. It runs beside them, can stop a command and, when trusted, clear what the two kinds are not sure of (D79).
- A new provider: implement the contract of its kind, add it to `job::FirstLayer` or `job::Llm` and its transport, measure its limits or prompts on `bench/`, and write them down in `bench/README.md`.

## Storage
Each value is sealed with its own random key (XChaCha20-Poly1305). For `session` and `always` the key is stored only sealed, once per lock. The Mac lock's copies open only in this Mac's Secure Enclave with a person present. For `open` the key lies beside the value: the Keychain item is the protection. The whole store is one item in the login Keychain, opened by its file and not through the search list, so descriptions, rules, levels, grants, Jev's key and the settings of the checkers have the same protection (D63). The log is a file beside the agent's socket, sealed with a key from the store (D97).

## Installed files
`secret-steward setup` signs a copy of the program with the user's key, checks that only the signature changed, and installs it with the checking program and the plugin in `/Library/Application Support/secret-steward`, owned by root. A drop-in in Claude Code's managed settings loads the plugin from there, before the user's own plugins. The program from Homebrew is only the source for the next setup.

## What enforces each rule
| Rule (`AGENTS.md`) | Check |
|---|---|
| 1, 2 | `crates/secret-steward/tests/architecture.rs`: crates, modules of the standard library, forbidden calls, the Swift half |
| 10 | The compiler: `unsafe_code = "forbid"` everywhere but `steward-mac`; the same test compares the lint tables |
| 3, 5 | Private fields and no `Desk` outside the core (the same test), a doc test that must not compile (`approval.rs`), the desk's tests |
| 4 | `request.rs` tests; the service compares the approved command with the one that was asked for |
| 3, 5, 6, 7 | The shared tests in `crates/steward-testkit/src/contract.rs`: every attack on everything that needs a yes |
| 6, 8 | `crates/secret-steward/tests/program.rs` |
| 7 (environment) | `home_dir` and `HOME` are forbidden text; tests of `steward-mac`, `steward-store` and setup; `scripts/plugin-reach` for the plugin |
| 9 | An answer of a checker has no field that approves, and a client has no operation that says a check was done; tests of `decide.rs` and `service.rs` |

Rust and TypeScript say some things twice: limits, error codes, the helper's path. `crates/secret-steward/tests/languages.rs` compares them. The prompts that were measured have their hashes in `crates/steward-check/src/claude.rs`.

Tests cannot show that a window is honest or that a person read it. No release step checks the real window (D60); `just try-window` shows it.
