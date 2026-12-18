# Changelog

## 0.1.0 (2026-12-17)

First release. It replaces the secret-input plugin.

- A program signed with the user's own key stores the secrets, asks in its own window with Touch ID or the Mac password, runs the command and masks the output.
- Three protection levels per secret: no prompt, once per session, always ask.
- A secret can list the programs that may use it.
- The program and the plugin are installed where only an administrator can write.
- Secrets stored by secret-input are not moved: type them again.
