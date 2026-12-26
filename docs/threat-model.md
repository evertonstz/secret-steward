# Threat model

## What this protects against
- **Another program of the same user reads a stored value.** Values are sealed. The store is one item in the login Keychain that only a program signed with the user's own key can read. The helper finds it by the home folder the system names, so another program cannot point it at a store of its own with `HOME` or the Keychain's search list. For `session` and `always` secrets the key to each value is also sealed by the Secure Enclave and opens only with a finger or the Mac password.
- **Claude, or a script it starts, uses a protected secret unseen.** `always` asks for every command and shows it. `session` asks once per secret and Claude session.
- **A risky command goes past the checks.** The helper checks every command before a value opens, whoever sent it. A caller cannot say that a check was done, and a check that fails or cannot tell asks the person.
- **Text in a command or a script steers the program that judges it.** The checks, and the parser that reads the command for them, run in a program of their own, with no access to the store, nothing of the caller's environment and no tools. One that hangs is ended. It answers; the helper decides. The signature of the running Claude Code is checked before it gets the command.
- **A value ends up in Claude's context by accident.** The helper masks the output before Claude Code receives it. The plugin never holds a value.
- **Another program edits the plugin, the rules or the levels.** The plugin and helper live in a folder only an administrator can write. The rules live in the store. A looser change, a grant, a new lock, a new value for a protected secret and a removal need a touch, whatever the secret's level.
- **A request is changed on the way.** The text that is shown is the text that runs. An answer is bound to its hash, works once and expires, and a lock has to open with it, also for a change. Characters that hide, reorder or imitate a blank are shown as `\u{..}`, and the window draws right-to-left letters from left to right.
- **Another program clicks for the person.** Where a click is enough, only one from a mouse or trackpad counts: macOS says which events a program posted, and then the window asks for a touch. No key says yes.
- **A touch meant for something else.** Touch ID turns on only after the whole card was in plain sight for a second, and turns off while another program's window lies over it or ours is not in front. A command that does not fit is read to its end first.
- **A program from before an update.** It carries the same signature, so each side of the socket also checks that the other runs from the same file, which only an administrator can write.

## What it does not protect against
- **An approved program misusing the value.** `psql` gets the password. A program replaced on PATH gets it too; the window shows the resolved path of a listed program.
- **A `no prompt` secret being used.** Any local program can ask the helper to run a command with it. The checks look at that command too, but they are models and can be wrong. It cannot read the store, but a command can print or send the value.
- **A script of the same Claude session reusing a `session` secret** while it is open. There is no one-time pass between plugin and helper (D36).
- **Whoever can publish a release.** The formula names a tag and no commit, so the maintainer's GitHub account decides what Homebrew builds and what you then sign.
- **Setup trusts what Homebrew installed, when it runs.** `secret-steward setup` signs the program that runs and installs the plugin it finds next to it, as root. A program of the same user that can write the Homebrew folder before setup can replace the binary (it then sees the passphrase) or the plugin (it is copied into the administrator-only folder). Setup does not check them against a published checksum. After that it trusts no file twice: it compares the signed program with the one it read, and root checks its own copies against hashes from memory and the program against the user's certificate, with no entitlement. Install only from the maintainer's tap, and look at the folder's owner before running it. The reminder that an update is ready reads only a version number from that folder; it is no proof that the update is genuine.
- **The signing key while setup uses it.** For about a second it lies in a Keychain of its own in a private folder. A program of the same user that waits for that moment can sign with it.
- **An old signed copy with its own old agent.** The two accept each other. Such a pair shows its old window, and a touch there opens a secret as it did in that version.
- **Typing in a terminal.** The passphrase is typed in `setup`'s terminal, and another program of the same user can open that terminal and read along.
- **A Keychain box that another program raises.** macOS names the program that asks for the store as that program calls itself. After an update setup opens the store once, so that the real box comes then, and tells the person to refuse any other. Someone who allows a false one gives away the values of `open` secrets and all names and rules; `session` and `always` values stay sealed.
- **Checks that are wrong.** A model can clear a command that leaks, and a command can be written to mislead it. For a secret that matters, use "always ask" and read the command.
- **An outside checker.** It runs as the person and sees commands, rules and scripts. Trusting one lets it clear commands the built-in checks are not sure about. The trust is for the fingerprint of one file: what that file loads can change unseen, and a program that swaps the file at the right moment can answer in its place.
- **A program that waits for a check.** One of the same user can start in place of Claude Code, leave a part of itself behind and become the real one before its signature is looked at. Such a part can answer for it. It can also try to read Jev's key out of the checking program while that runs.
- **A program with the Accessibility permission, or a remote-control tool that acts as hardware.** macOS may not say that its clicks are made up. It can click; it cannot touch.
- **The window with the secrets.** Any program can press its buttons. Each only opens a question, which needs its own click or touch.
- **Someone who knows the Mac password**, or an administrator.
- **A second user of the same Mac.** One user can have the program. Setup refuses a second one (from 0.7.2 on), but any administrator can remove or replace it.
- **Claude Code's built-in guard.** Setup's settings file counts for the whole Mac and leaves the guard out when the person's own plan is a personal one. Another user with a Team or Enterprise login, or a later change of plan, is without the guard until setup runs again.
- **A passphrase that is weak, reused or seen.** The passphrase makes the signing key, and the Keychain gives the store to any program signed with that key. Whoever knows or guesses it can sign a program of their own that macOS takes for this one: it reads all names and rules and the values of `open` secrets; `session` and `always` values stay sealed by the Secure Enclave and need a touch. The public certificate is in the signed program, so a guess can be checked offline. Setup refuses one under 16 characters and the derivation is slow on purpose (Argon2id); the rest is the person's: random words from a password manager, used nowhere else.
- **A deleted or replaced store.** Another program of the user can delete the Keychain item. That loses the secrets and reveals none.
- **A value a command writes to a file.** The output is masked, a file is not. After `echo $X > f`, a later `Read`, `Grep` or `cat f` that uses no secret shows the value to Claude. The checks ask whether a command writes a value to a file, and a block rule can refuse it.
- **Transformed output.** A value that a command reverses, splits or encrypts is not recognised.
- **Other credentials in an answer.** The helper masks the values it holds. A password inside a response that a command fetched is not one of them: Claude is told to keep such a response in a pipe or a variable, and a block rule on the secret can refuse to save it.
- **The log and a locked secret.** The log hides every value that is open. A value of a secret that stayed locked, typed straight into the command, cannot be found, so it stands in the log (D109). The log is encrypted, and reading it takes a touch.
- **Short values.** A value under 4 bytes is not masked, and the base64, hex and URL forms only from 8 bytes on: shorter ones match by chance.
- **A value in an argument list.** `psql "$DB_URL"` puts it there, where other programs of the same user can read it with `ps`. The helper does only what the approved command says.
- **A script that changes after it was checked.** The checks read the files a command runs; nothing holds them still until it runs. `/secret allow-refused` and a remembered check are tied to the scripts that could be read.
- **What only zsh runs.** A bash parser finds the scripts a command runs. A zsh form that it reads as plain words can run a script that is neither shown to the checks nor named as "Not read". The known ones (zsh's precommand words, a bare `(` such as a glob qualifier) are caught; others may not be.
- **Letters that look alike.** A Cyrillic `е` is drawn as it is, in every window.
- **The person's own command hooks.** Claude Code's `PreToolUse` hooks see the wrapped command, in which the original is one quoted argument. A hook that looks only at the start of a command does not match it. Permission rules are asked about the original.
- **What the checks read leaves the Mac.** A command that uses a secret, its rules and the texts of the scripts it runs go to Anthropic through the person's Claude Code, to TypeSafe where a key for it is set, and to an outside checker. Values the helper can open are masked first. While a secret is locked its scripts are not sent, but the command is: a value that Claude wrote into it by hand would go along.
- **A window that lies, or a person who does not read.** Tests cannot check either.

## Who each plug trusts
| Plug | Trusts |
|---|---|
| Mac window (approver) | macOS LocalAuthentication, this program's signature |
| Enclave lock (lock) | The Secure Enclave of this Mac |
| Checker | Nothing, until the person trusts an outside one by its fingerprint. The built-in ones can clear a command; `claude` must be signed by Anthropic |
| Transport | None ships in this release. Whatever is added is never trusted: it can lose a request, never approve one |
