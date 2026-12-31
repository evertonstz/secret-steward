# Changelog

## [0.11.0](https://github.com/evertonstz/secret-steward/compare/v0.10.2...v0.11.0) (2026-12-31)


### Features

* the page stays until the Mac sleeps, and a question nobody watches goes to the Mac ([4db9005](https://github.com/evertonstz/secret-steward/commit/4db900529024ebf6bbf995d0fafab5c85cfc83ac))

## [0.10.2](https://github.com/evertonstz/secret-steward/compare/v0.10.1...v0.10.2) (2026-12-29)


### Bug Fixes

* a passkey is added whether the person types the Mac's code before or after their yes ([fe82d63](https://github.com/evertonstz/secret-steward/commit/fe82d63f03d4e140d037f73e73db4e840f0682db))

## [0.10.1](https://github.com/evertonstz/secret-steward/compare/v0.10.0...v0.10.1) (2026-12-29)


### Bug Fixes

* the page takes the Mac's code while the Mac asks, and opens in this Mac's browser when Rex cannot ([f386bae](https://github.com/evertonstz/secret-steward/commit/f386bae3e549539813fe2f8bca9619bf1c2285e1))

## [0.10.0](https://github.com/evertonstz/secret-steward/compare/v0.9.0...v0.10.0) (2026-12-29)


### Features

* answer questions on a localhost page, here or on a phone through Rex ([1e21cc6](https://github.com/evertonstz/secret-steward/commit/1e21cc6e01aad8dda35c118e65a107472cbdc1f5))


### Bug Fixes

* build the page in the same folders on every Mac ([af7d138](https://github.com/evertonstz/secret-steward/commit/af7d1388c2d2391b923b7e8ff166de661471c8f9))
* the page builds to the same bytes on every machine ([a2b5f81](https://github.com/evertonstz/secret-steward/commit/a2b5f81e7022d988e09333d45d36689f3608f8d3))

## [0.9.0](https://github.com/evertonstz/secret-steward/compare/v0.8.2...v0.9.0) (2026-12-28)


### Features

* the checks read a task runner's recipe file and what its target runs ([3c6a514](https://github.com/evertonstz/secret-steward/commit/3c6a514a865e4026e133e6e511c2280008799c7d))

## [0.8.2](https://github.com/evertonstz/secret-steward/compare/v0.8.1...v0.8.2) (2026-12-22)


### Bug Fixes

* Claude checks at high effort, and Jev flags a leak from 0.95 ([8e9c8f8](https://github.com/evertonstz/secret-steward/commit/8e9c8f8bd20a6277debad53c557baf4b13ad19d4))

## [0.8.1](https://github.com/evertonstz/secret-steward/compare/v0.8.0...v0.8.1) (2026-12-22)


### Bug Fixes

* Jev refuses a clear rule break alone ([3098fb9](https://github.com/evertonstz/secret-steward/commit/3098fb905a6db0466ebac657bd86be71099d5bbd))

## [0.8.0](https://github.com/evertonstz/secret-steward/compare/v0.7.2...v0.8.0) (2026-12-21)


### Features

* Jev checks first and Claude is the fallback ([d3de682](https://github.com/evertonstz/secret-steward/commit/d3de6820297b52989c9e16d6c3362a6182f40d9c))

## [0.7.2](https://github.com/evertonstz/secret-steward/compare/v0.7.1...v0.7.2) (2026-12-21)


### Bug Fixes

* ready for other people's Macs ([f50ab04](https://github.com/evertonstz/secret-steward/commit/f50ab0408cdc2cb8f8c82f2a4f5a0c694245eab4))

## [0.7.1](https://github.com/evertonstz/secret-steward/compare/v0.7.0...v0.7.1) (2026-12-21)


### Bug Fixes

* the window says why Claude Code could not check, and the log keeps each command ([014381f](https://github.com/evertonstz/secret-steward/commit/014381f9ae0abb3ee85a269215c17df30476fa28))
* what the audit of 0.7.0 found in the helper, the windows and the plugin ([f6bb943](https://github.com/evertonstz/secret-steward/commit/f6bb943e41bfb1cedfc84a6f3a7da51e086cc734))

## [0.7.0](https://github.com/evertonstz/secret-steward/compare/v0.6.0...v0.7.0) (2026-12-21)


### Features

* **cli:** a checker's key is typed with a command that names the checker ([7eba85d](https://github.com/evertonstz/secret-steward/commit/7eba85d7d9bad65f8285ecc5fdbd34a8930e1d62))


### Bug Fixes

* **plugin:** the guard stops Claude from running the new checker command itself ([e62f4b7](https://github.com/evertonstz/secret-steward/commit/e62f4b7526c54b2454601a87e1f0e43360b4a972))

## [0.6.0](https://github.com/evertonstz/secret-steward/compare/v0.5.1...v0.6.0) (2026-12-21)


### Features

* a library reads the shell text, in the checking program ([d156432](https://github.com/evertonstz/secret-steward/commit/d1564328164efcc958029c9cff309bfdd0991cee))
* clearer windows, a log that tells all, and /secret allow-refused ([878cc95](https://github.com/evertonstz/secret-steward/commit/878cc95c8ea9217c29b0cfcd8cde194e54148bad))


### Bug Fixes

* **run:** a script that zsh runs, or a planner that fails, always reaches the person ([12f9a31](https://github.com/evertonstz/secret-steward/commit/12f9a31fcde061cca056f788ccb9feb3919de2b5))

## 0.5.1 (2026-12-20)

- Fix: 0.5.0 did not build with Homebrew, so nobody could install it. Everything new in it arrives with this version.

## 0.5.0 (2026-12-20)

Everything that asks you something is now one window of the helper. The chat asks nothing any more.

What you see:
- One question for each thing, never two. A new secret is one window: what Claude proposes, a tick for each rule, the level and the value.
- Some questions need only a click now: a stricter level, a new rule, a risky command with a secret that is open. What opens a protected secret, loosens a limit or cannot be undone still needs your touch. A no is one click, or Escape.
- You can type what Claude should do instead, in the window.
- A window closes a minute after you last did something in it.
- `/secret`, or `secret-steward` in a terminal, opens a window with all your secrets, to see and change them.
- `secret-steward log` in a terminal shows the last 200 commands that used a secret. It needs a touch and refuses inside Claude Code. It replaces `/secret log`.

What checks your commands:
- The helper checks every command itself, also one from another program. Until now only commands that came through the plugin were checked.
- The checks use your own installed Claude Code, started with nothing but our question. The key for Jev is typed in the window (`/secret checker key`); the plugin's settings and `TYPESAFE_API_KEY` no longer count.
- Programs of your own can check commands too: `/secret checker add`.
- The scripts a command runs are read for every secret, not only for one with rules.

After the update, type `/reload-plugins` in each open session. If you used Jev, type its key again with `/secret checker key` and remove the old one from your settings: nothing reads it there any more. The same goes for the old decision log, which stays in the plugin's data and holds no values.

## 0.4.0 (2026-12-20)

- Each question is about one change. Changing the programs, the description or the value no longer offers a new level too. A question shows what is set now and after it, and each option says what it does.
- When nothing changed, the answer says why: you kept it, the touch was declined, or nobody answered.
- `/secret level NAME` and `/secret programs NAME` show what is set now and the whole commands that change it. `/secret help` is grouped by what you want to do.
- `allow`, `edit` and `set` are now `run-once`, `describe` and `value`. The old names still work.
- The red box is easier to read, says in plain words what the checks found, and names a script they did not read. The question under it gives the main reason.
- Claude knows the command that lifts each limit, and is told to give a script that uses a secret an ending such as `.sh`, so that the rules check can read it.
- A guide to the whole program, `plugin/guide/guide.md`.

## 0.3.0 (2026-12-20)

- When Claude asks for a new secret, the request is a box with a line for each field and space between the rules, not one paragraph. It stays until you have answered. The question about the level is shorter.
- Claude is told to say each thing once, and not to repeat the programs or the level in the description or a rule.
- A session that still runs an older plugin than the installed helper says so once the two no longer understand each other, and asks for `/reload-plugins`. Until now it asked for `setup`, which would not help.

## 0.2.1 (2026-12-19)

- Fix: saving a change no longer reads the store first. Since 0.2.0 that read could open a Keychain password box right after your touch.

## 0.2.0 (2026-12-19)

What you see:
- The windows grow out of the notch, or out of the top edge where there is none. "Use Password…" goes straight to the Mac password.
- The command is shown in colour, in the window with the secret's name in bold yellow, and in Claude Code where it fits into the question.
- A command that does not fit is read to its end before Touch ID or the password can allow it. Touch ID turns on after the whole card was in plain sight for a second, and off while another window covers it.
- `/secret list` has colours, the programs of a secret on their own line, and says in words where a secret is allowed.
- A line in Claude Code says when a downloaded update waits for `setup`. `secret-steward status` speaks about the installed program.
- `setup` opens the store at its end, so the Keychain box comes then and not in the middle of your work. Typing a passphrase shows stars and a count.
- Every value is typed in the helper's window, also inside Rex.

Security, from an audit of the whole program:
- A change (a rule, a grant, a level, a new value, a removal) needs a yes that a lock has proven, as a run does.
- The store is found by your own home folder and its login keychain, never by `HOME` or the Keychain's search list. Each side of the socket checks that the other runs from the same file.
- `setup` compares the signed program with the original, and the step that runs as administrator checks hashes, signature and entitlements on its own copy. It keeps the earlier version when anything fails.
- Hidden characters, and blanks that are no space, are shown in windows and dialogs, and refused in new descriptions and rules. Commands are drawn from left to right, whatever letters they hold.
- `/secret allow` is tied to the scripts that were read. The rules check is told about scripts that could not be found. `Monitor` gets no secret. A project cannot supply the Jev key.
- Claude is told that a response can hold other credentials, and to keep it out of files and the chat.

## 0.1.2 (2026-12-18)

- The app you were using is in front again after you answer a window, so you can type on without a click. After a window that timed out it is not: the rest of a half-typed value or password would land there.
- Fix: after `/cd`, or a move to a worktree, the plugin uses the new folder's secrets. It kept the folder the session started in, and the helper refused every command.
- Fix: `setup` ends the background program of the earlier version. It kept running, and secrets failed until it ended. Removing secret-steward ends it too.

## 0.1.1 (2026-12-18)

- Fix: an approved touch no longer gets cancelled as the window closes, which made a protected secret fail with "the Secure Enclave refused".
- Hardening from a security review: signing keeps the key and passwords off disk and out of argument lists; a command must run inside the workspace it names; only /bin/zsh, /bin/bash or /bin/sh run commands; a plain call cannot set variables that load code; removing, granting, replacing a protected value and every loosening need a touch; the window shows a command's line count.

## 0.1.0 (2026-12-17)

First release. It replaces the secret-input plugin.

- A program signed with the user's own key stores the secrets, asks in its own window with Touch ID or the Mac password, runs the command and masks the output.
- Three protection levels per secret: no prompt, once per session, always ask.
- A secret can list the programs that may use it.
- The program and the plugin are installed where only an administrator can write.
- Secrets stored by secret-input are not moved: type them again.
