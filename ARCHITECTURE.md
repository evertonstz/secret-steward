# Architecture

One pure core holds every rule. How the person is asked, how bytes travel and what opens a secret are three plugs around it (D50).

## Parts
`architecture.toml` is the only list of which part may use which. `crates/secret-steward/tests/architecture.rs` checks it against the real dependencies.

| Part | Job |
|---|---|
| `steward-core` | The request text, approvals, sealing, sessions, plain calls, masking, and `Service`, which decides what runs |
| `steward-store` | One item in the login Keychain that only this signed program can read |
| `steward-run` | Runs the command in a shell, or a plain call without one, and streams masked output |
| `steward-mac` | The approval window, the Secure Enclave lock, signature checks. Swift in its `swift/` folder |
| `secret-steward` | Command line, background agent and setup. The only place parts are connected |
| `steward-testkit` | Fakes and the shared tests. Never shipped |

## Processes
- **The command** (`secret-steward call`, `run`, `cwd`, `type`) lives for one request. The plugin or Claude's Bash starts it.
- **The agent** (`secret-steward agent`) starts on demand, one per user. It alone reads the store, shows windows and holds open values. It ends after ten idle minutes with nothing open.
- They talk over a Unix socket in `~/Library/Application Support/secret-steward`. Each checks, from the socket's audit token, that the other is the same signed program, before a byte is sent or read.
- A Claude Code session is the nearest process above the command that carries Anthropic's signature, with its start time.

## One protected run
1. The plugin wraps the command and sends its findings with `warn`.
2. `run` sends the command to the agent. The service checks the folder and the program list.
3. The core writes the request text. The approver shows it and answers with the text's hash and a proof.
4. The core checks the answer and makes an approval. The lock uses it up and opens one key; the key opens one value.
5. The command process gets the approved text's command and the value, runs it and masks the output.

`session` secrets skip 3 and 4 while they are open; `open` secrets always do.

## Storage
Each value is sealed with its own random key (XChaCha20-Poly1305). For `session` and `always` the key is stored only sealed, once per lock. The Mac lock's copies open only in this Mac's Secure Enclave with a person present. For `open` the key lies beside the value: the Keychain item is the protection. The whole store is one Keychain item, so descriptions, rules, levels and grants have the same protection (D63).

## Installed files
`secret-steward setup` signs a copy of the program with the user's key and installs it with the plugin in `/Library/Application Support/secret-steward`, owned by root. A drop-in in Claude Code's managed settings loads the plugin from there, before the user's own plugins. The program from Homebrew is only the source for the next setup.

## What enforces each rule
| Rule (`AGENTS.md`) | Check |
|---|---|
| 1, 2, 10 | `crates/secret-steward/tests/architecture.rs` |
| 3, 5 | Doc tests that must not compile (`approval.rs`, `secret.rs`), and the desk's tests |
| 4 | `request.rs` tests; the service compares the approved command with the one that was asked for |
| 5, 6, 7 | The shared tests in `crates/steward-testkit/src/contract.rs` |
| 6, 8 | `crates/secret-steward/tests/program.rs` |
| 9 | `warn` has no field that approves; `service.rs` tests |

Tests cannot show that a window is honest or that a person read it. No release step checks the real window (D60); `just try-window` shows it.
