---
paths: ["crates/**"]
---
# Rust rules
- Read `ARCHITECTURE.md` before a design change. New dependency between our crates: `architecture.toml` first, with the maintainer's OK.
- The core gets time, randomness, storage and people through the traits in `plug.rs`. It never reaches for them.
- A value is a `Secret`. `expose()` is the only way to its bytes: keep each use short, and never put the result in a message, a log or an error.
- Errors toward the caller are `Fail`: a code from `docs/protocol.md` and one plain sentence without values.
- When something is unclear or fails, refuse. A store that cannot be read is never an empty one.
- No `unwrap`, `expect` or panic outside tests.
- Tests are hermetic: fakes from `steward-testkit`, temporary folders, made-up values. Never the real Keychain item or the installed program.
