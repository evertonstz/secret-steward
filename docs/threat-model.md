# Threat model

## What this protects against
- **Another program of the same user reads a stored value.** Values are sealed. The store is one Keychain item that only a program signed with the user's own key can read. For `session` and `always` secrets the key to each value is also sealed by the Secure Enclave and opens only with a finger or the Mac password.
- **Claude, or a script it starts, uses a protected secret unseen.** `always` asks for every command and shows it. `session` asks once per secret and Claude session.
- **A value ends up in Claude's context by accident.** The helper masks the output before Claude Code receives it. The plugin never holds a value.
- **Another program edits the plugin, the rules or the levels.** The plugin and helper live in a folder only an administrator can write. The rules live in the store. A looser change, a grant, a new lock, a new value for a protected secret and a removal need a touch, whatever the secret's level.
- **A request is changed on the way.** The text that is shown is the text that runs. An answer is bound to its hash, works once and expires.

## What it does not protect against
- **An approved program misusing the value.** `psql` gets the password. A program replaced on PATH gets it too; the window shows the resolved path of a listed program.
- **A `no prompt` secret being used.** Any local program can ask the helper to run a command with it, or replace its value. It cannot read the store, but a command can print or send the value.
- **A script of the same Claude session reusing a `session` secret** while it is open. There is no one-time pass between plugin and helper (D36).
- **Setup trusts what Homebrew installed, when it runs.** `secret-steward setup` signs the program that runs and installs the plugin it finds next to it, as root. A program of the same user that can write the Homebrew folder before setup can replace the binary (it then sees the passphrase) or the plugin (it is copied into the administrator-only folder). Setup does not check them against a published checksum. Install only from the maintainer's tap, and look at the folder's owner before running it. The reminder that an update is ready reads only a version number from that folder; it is no proof that the update is genuine.
- **A Keychain box that another program raises.** macOS names the program that asks for the store as that program calls itself. After an update setup opens the store once, so that the real box comes then, and tells the person to refuse any other. Someone who allows a false one gives away the values of `open` secrets and all names and rules; `session` and `always` values stay sealed.
- **The plugin's warnings.** They are the plugin's words, labelled as such and capped in size. Any local program can send `warn` for a ticket it knows, or send nothing, so the window's "AI checks" lines are advice, not proof.
- **Someone who knows the Mac password**, or an administrator.
- **A short passphrase.** The public certificate is in the signed program, so a guess can be checked offline. The derivation is slow on purpose (Argon2id); use a long passphrase.
- **A deleted or replaced store.** Another program of the user can delete the Keychain item. That loses the secrets and reveals none.
- **Transformed output.** A value that a command reverses, splits or encrypts is not recognised.
- **A window that lies, or a person who does not read.** Tests cannot check either.

## Who each plug trusts
| Plug | Trusts |
|---|---|
| Mac window (approver) | macOS LocalAuthentication, this program's signature |
| Enclave lock (lock) | The Secure Enclave of this Mac |
| Transport | None ships in this release. Whatever is added is never trusted: it can lose a request, never approve one |
