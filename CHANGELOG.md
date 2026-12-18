# Changelog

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
