# Architecture

One pure core holds every rule. How the person is asked, how bytes travel and what opens a secret are three plugs around it (D50).

## Parts
`architecture.toml` is the only list of which part may use which, our own and other crates. `crates/secret-steward/tests/architecture.rs` checks it against the real dependencies and the sources.

| Part | Job |
|---|---|
| `steward-core` | The request text, what an approver shows of it (`Sheet`), approvals, sealing, sessions, plain calls, masking, and `Service`, which decides what runs |
| `steward-store` | One item in the login Keychain that only this signed program can read |
| `steward-run` | Runs the command in a shell, or a plain call without one, and streams masked output |
| `steward-mac` | The approval window and its colours, the Secure Enclave lock, signature checks. Swift in its `swift/` folder |
| `secret-steward` | Command line, background agent and setup. The only place parts are connected |
| `steward-testkit` | Fakes and the shared tests. Never shipped |

## Processes
- **The command** (`secret-steward call`, `run`, `cwd`) lives for one request. The plugin or Claude's Bash starts it.
- **The agent** (`secret-steward agent`) starts on demand, one per user. It alone reads the store, shows windows and holds open values. It ends after ten idle minutes with nothing open.
- They talk over a Unix socket in `~/Library/Application Support/secret-steward`, with the home folder from the system's user database, never `HOME`. Each checks, from the socket's audit token, that the other is the same signed program, from the same file, before a byte is sent or read.
- Typing a value in a Rex terminal (`secret-steward type`) is kept but off, behind `TYPES_IN_REX` (D66).
- A Claude Code session is the nearest process above the command that carries Anthropic's signature, with its start time.

## One protected run
1. The plugin wraps the command and sends its findings with `warn`.
2. `run` sends the command to the agent. The service checks the folder and the program list.
3. The core writes the request text. The approver shows it and answers with the text's hash and a proof.
4. The core checks the answer and makes an approval. The lock uses it up and opens one key; the key opens one value.
5. The command process gets the approved text's command and the value, runs it and masks the output.

`session` secrets skip 3 and 4 while they are open; `open` secrets always do.

A change that loosens a secret goes the same way. Where it opens no value, the lock opens a fresh key instead: a yes that only says yes, as a transport could forge it, changes nothing.

## Storage
Each value is sealed with its own random key (XChaCha20-Poly1305). For `session` and `always` the key is stored only sealed, once per lock. The Mac lock's copies open only in this Mac's Secure Enclave with a person present. For `open` the key lies beside the value: the Keychain item is the protection. The whole store is one item in the login Keychain, opened by its file and not through the search list, so descriptions, rules, levels and grants have the same protection (D63).

## Installed files
`secret-steward setup` signs a copy of the program with the user's key, checks that only the signature changed, and installs it with the plugin in `/Library/Application Support/secret-steward`, owned by root. A drop-in in Claude Code's managed settings loads the plugin from there, before the user's own plugins. The program from Homebrew is only the source for the next setup.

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
| 9 | `warn` has no field that approves; `service.rs` tests |

Rust and TypeScript say some things twice: limits, error codes, the helper's path. `crates/secret-steward/tests/languages.rs` compares them. The prompts that were measured have their hashes in the plugin's tests.

Tests cannot show that a window is honest or that a person read it. No release step checks the real window (D60); `just try-window` shows it.
