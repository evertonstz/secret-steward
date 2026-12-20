# secret-steward

Claude Code can use your secrets without reading them. It writes `GH_TOKEN="$GITHUB_TOKEN_x7k2p9" gh api user`; a program signed with your own key asks you, puts the value in, runs the command and hides the value in the output.

## Install
See `CONTRIBUTING.md`. `secret-steward setup` asks for two things:
- **A passphrase you make up.** It signs the program, so that macOS gives your secrets to this program only. It is stored nowhere. You type it again after each update. Without it, every secret must be typed again.
- **Your Mac password**, to install where other programs cannot change anything.

## Use
Ask Claude for something that needs a credential, or type `/secret add GITHUB_TOKEN what it is for`. You type the value into the helper, with hidden typing. Claude only learns the name.

Each secret has its own protection:

| | When it asks | Good for |
|---|---|---|
| **No prompt** | Never. Any program of yours could use it through the helper | Test keys |
| **Once per session** (suggested) | Once per Claude session; again after the screen locks or 30 unused minutes | Most tokens |
| **Always ask** | For every command, which the window shows whole | Production |

You answer in a window of the program, with your finger or your Mac password; where nothing gets less protected, with a click. A question nobody answers within a minute is a no. `/secret`, or `secret-steward` in a terminal, opens a window with all your secrets.

Two more limits per secret:
- **Rules**, in words: "no writes", "ask before deleting". AI checks read every command against them, through your own Claude Code. They can stop a command or warn you, never approve one.
- **Programs**: with `psql` on the list, only a plain `psql` command may use the secret. No pipes, no scripts.

`/secret help` lists the commands, and `plugin/guide/guide.md` explains everything. Making a secret stricter is free; making it looser takes a touch.

## What it does not do
It does not stop a program you approved from misusing the value it gets. `docs/threat-model.md` has the whole list.

## Remove
`secret-steward uninstall`, then `brew uninstall secret-steward`. The stored secrets stay in one Keychain item named `secret-steward`.
