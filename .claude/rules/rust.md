---
paths: ["crates/**"]
---
# Rust rules
- Read `ARCHITECTURE.md` before a design change. New dependency, ours or another crate: `architecture.toml` first, with the maintainer's OK.
- The core gets time, randomness, storage and people through the traits in `plug.rs`. It never reaches for them.
- A value is a `Secret`. `expose()` is the only way to its bytes: keep each use short, and never put the result in a message, a log or an error.
- Errors toward the caller are `Fail`: a code from `docs/protocol.md` and one plain sentence without values.
- When something is unclear or fails, refuse. A store that cannot be read is never an empty one; only "not found" is, and a missing file that should be there is not "not found".
- A yes is spent by a lock: `seal::open_locked` where a value opens, `seal::prove` (through `confirm_change`) where none does. Never drop an `Approval`. A new operation that asks the person goes into `ACTS` in `contract.rs`.
- The caller sets the environment, the current folder and every file the user can write. The home folder is `Host::home`. Paths the caller names are compared with `policy::covers`, never with `starts_with`.
- A file in a folder the user can write is read once. What is signed, installed or run as root is checked against bytes or hashes held in memory, not against the file again.
- Text for a person goes through `request::visible` or `sheet::one_line`. Hidden characters are shown, never removed: what was removed still runs.
- A limit, code or path that the plugin also knows is compared in `crates/secret-steward/tests/languages.rs`.
- No `unwrap`, `expect` or panic outside tests.
- Saving the store reads nothing: macOS may ask the person about every read, and a box in the middle of a change looks like an attack.
- A test that makes a Keychain turns prompts off for its whole program (`no_prompts` in `steward-store`), never for one test: tests run side by side.
- Tests are hermetic: fakes from `steward-testkit`, temporary folders, made-up values. Never the real Keychain item or the installed program.
