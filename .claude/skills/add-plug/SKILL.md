---
name: add-plug
description: >
  Adds an approver (who asks the person), a transport (how bytes reach another device) or a lock (what opens a secret) to
  secret-steward, for example a localhost page, Tailscale, iroh, a passkey or a phone app. Load it before writing any such code.
---
# Add a plug

If any step needs a change to the core, the request text, another plug or an existing test, stop: the design was wrong. Ask the maintainer.

1. Read `docs/threat-model.md` and write down who the new plug makes the user trust. A new trust is the maintainer's decision.
2. Create one new crate, `crates/steward-<name>`. It depends on `steward-core` only, with `steward-testkit` for its tests.
3. Ask for the maintainer's OK, then add the crate to `architecture.toml`.
4. Point the shared tests at it: `lock_contract`, `transport_contract`, or `attack_contract` from `crates/steward-testkit/src/contract.rs`. Every attack must end in "no".
5. Implement the trait from `crates/steward-core/src/plug.rs`. An approver shows the request's own text and answers with its hash. A lock opens only with its own approver's proof. A transport gives up at the end time.
6. Connect it in `crates/secret-steward/src/mac.rs`. A new lock is off for every secret until the person adds it to one (D52).
7. Add its row to "Who each plug trusts" and to the table in `ARCHITECTURE.md`.
8. Finish with the `develop` loop, the `security-reviewer` agent included.
