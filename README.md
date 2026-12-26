<div align="center">

# secret-steward

**Secrets that Claude Code can use but not read.**

![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Rust and Swift](https://img.shields.io/badge/Rust_%2B_Swift-b7410e?logo=rust&logoColor=white)
![Claude Code plugin](https://img.shields.io/badge/Claude_Code-plugin-d97757)

[How it works](#how-it-works) • [Get started](#get-started) • [Limits](#limit-what-a-secret-can-do) • [Checkers](#checkers) • [Commands](#commands) • [Security](#security) • [Development](#development)

</div>

Claude needs your tokens and passwords to do real work, but a value pasted into the chat stays in its context. With secret-steward, Claude knows only a secret's name:

```sh
GH_TOKEN="$GITHUB_TOKEN_x7k2p9" gh api user
```

A signed program on your Mac, the helper, checks the command, asks you when it must, puts the value in, runs the command and hides the value in the output.

- **You type values into the helper's own window**, never into the chat.
- **You unlock protected secrets with Touch ID or your Mac password**, in a window that shows the command.
- **Each secret has its own limits**: when it asks, which programs may use it, what they may do and in which folders.
- **Every command is checked** for leaks, and against the rules you wrote, before a value is opened.

## How it works

```mermaid
flowchart LR
    C["Claude Code"] -->|"command with a secret's name"| P["Plugin"]
    P --> H["Signed helper"]
    H <-->|"risky? breaks a rule?"| K["AI checks"]
    H <-->|"touch or click"| Y["You"]
    H -->|"value put in"| R["Command runs"]
    R -->|"output, value hidden"| C
```

The checks can stop a command or warn you. They never approve one that needs you. A question that nobody answers counts as a no.

## Get started

> [!NOTE]
> This is young software by one person, and nobody else has audited it. Read the [limits](#security) before you trust it with a secret that matters.

You need:

- a Mac with Apple silicon or a T2 chip, and macOS 14 or later
- [Homebrew](https://brew.sh) and the Xcode command line tools; the program is built on your Mac
- Claude Code, a current version (tested with 2.1.353), signed in with your own account

```sh
brew tap evertonstz/secret-steward https://github.com/evertonstz/secret-steward
brew trust --formula evertonstz/secret-steward/secret-steward
brew install evertonstz/secret-steward/secret-steward
secret-steward setup
```

Run `setup` in a terminal outside Claude. It asks for two things:

- **A passphrase you make up**, of at least 16 characters. It makes the key that signs the program, and macOS gives your secrets to whatever program that key signed. Choose it as you would the password to all your secrets, because it is one: see below.
- **Your Mac password**, to install where other programs cannot change anything.

With the password it writes two things outside your home folder: the program in `/Library/Application Support/secret-steward`, and one settings file for Claude Code, `managed-settings.d/50-secret-steward.json` in `/Library/Application Support/ClaudeCode`. That file turns the plugin on for every user of the Mac and loads it before all other plugins, so your own `prependPlugins` and `appendPlugins` no longer count. Only one user of a Mac can store secrets. `secret-steward uninstall` removes both.

> [!IMPORTANT]
> The passphrase is stored nowhere, and you need it again for each update. If you lose it, you must type every secret again.
>
> Whoever knows or guesses it can sign a program of their own that macOS takes for this one. That program reads the names and rules of your secrets and the values of "no prompt" ones; the others still need your finger. The certificate is inside the program, so a guess can be tried offline, as fast as the guesser's computer allows. Use four or more random words from a password manager, used nowhere else, and never type it where Claude can see it.

Then type `/reload-plugins` in each open Claude Code session and add your first secret:

```text
/secret add GITHUB_TOKEN repo scope, for gh
```

You type the value into the window that opens. You can also ask Claude for something that needs a credential: it then opens the same window for you.

## Limit what a secret can do

The **level** decides when the helper asks for your touch:

| Level | When it asks | Good for |
|---|---|---|
| **No prompt** | Never; a risky command waits for a click | Test keys |
| **Once per session** (suggested) | Once per Claude session, and again after the screen locks or 30 unused minutes | Most tokens |
| **Always ask** | For every command | Production |

> [!WARNING]
> Any program of yours can use a "no prompt" secret through the helper. Only the checks and the secret's other limits stand in the way.

Three more limits work beside it:

- **Rules**, in plain words. A block rule refuses a command ("never push to main"); an ask rule stops it for your OK ("ask before deleting").
- **Programs.** With `psql` on the list, only a plain `psql` command may use the secret: no pipes, no `&&`, no redirection.
- **Folders.** A secret works in the folder where you added it and the folders below. Anywhere else, you allow it first.

Claude can propose stricter limits. Only you can loosen one, and that always takes a touch.

## Checkers

Two AI checkers are built in. They look for two things: whether a command may leak the value, and whether it breaks one of your rules.

| Checker | Runs through | Setup | Typical time |
|---|---|---|---|
| **Claude Haiku** | Your own Claude Code, on your plan | None | 2 to 4 seconds |
| **Jev**, by TypeSafe (optional) | TypeSafe's API | A key from TypeSafe | 0.2 to 0.3 seconds |

Haiku works alone. With Jev, Jev checks first and Haiku is the fallback:

- **Jev answers first.** What Jev is sure about is settled at once: in our tests of 0.8.0, the leak question for about 2 commands in 5, and the rules for about half of the commands, counting only rules it was sure were kept. Haiku is asked only about what Jev left open, so most commands wait less and use less of your plan.
- **Jev refuses alone too.** When Jev is sure a block rule is broken, the command is refused without asking Haiku. In our tests no command that followed its rules was refused that way in the tuning set, and 1 of 176 in the held-out set (an ask rule, so it asked).
- **Haiku decides what Jev is not sure of.** Without a key for Jev, Haiku decides alone. When Jev does not answer, a break Haiku sees makes the window ask you.
- **Unrelated hosts are refused.** When Jev sees the value going to a host that is not its own service, and the command names an address, the command does not run.

To add Jev, type `/secret checker key jev` and enter the key in the helper's window. `/secret checkers` shows what is in use.

You can also add up to 4 programs of your own with `/secret checker add <name> <path>`. The [guide](plugin/guide/guide.md#choose-what-checks-my-commands) explains how.

## Commands

| In Claude Code | What it does |
|---|---|
| `/secret` | Opens a window with all your secrets and their limits |
| `/secret add <BASE_NAME> <what it is for>` | Stores a new secret |
| `/secret level <NAME> no-prompt\|once\|always` | Changes when it asks |
| `/secret programs <NAME> <program>...` | Sets which programs may use it |
| `/secret rule add <NAME> block\|ask <text>` | Adds a rule |
| `/secret grant <NAME>` | Allows it in this folder |
| `/secret allow-refused` | Lets the last refused command run once |
| `/secret help` | Lists all commands |

| In a terminal | What it does |
|---|---|
| `secret-steward` | Opens the same window |
| `secret-steward log` | Shows the last commands that used a secret |
| `secret-steward status` | Shows the installed version, and whether an update waits |

The [guide](plugin/guide/guide.md) explains every command, question and message, and how to [update](plugin/guide/guide.md#update) or [remove](plugin/guide/guide.md#remove-it) the program.

## Security

Each value is encrypted with its own key, in a Keychain item that only the program signed with your key can read. That key is made from your passphrase, so the passphrase guards everything: a weak or reused one lets another program pass for this one. Except for "no prompt" secrets, the value's key is itself locked by the Mac's Secure Enclave and opens only with your finger or Mac password.

Know these limits before you rely on it:

- **A program you approve can misuse the value it gets.** Read the command before you say yes.
- **The checks are AI models and can be wrong.** Use "always ask" for a secret that matters.
- **The checks send data off your Mac, and use your Claude plan.** The command, your rules and the scripts it runs go to Anthropic through your own Claude Code, where they count towards your limits, and to other checkers only if you add them. Stored values are hidden first, except that of a locked secret typed straight into a command.
- **Only the value itself and its common encodings are hidden in the output.** Other credentials in an answer are not, nor is a value that a command changes, for example by reversing it.

The [threat model](docs/threat-model.md) has the whole list. [SECURITY.md](SECURITY.md) says how the project is kept secure, and how to report a hole.

## Development

[just](https://github.com/casey/just) runs everything:

```sh
just ci            # the full gate, required before every push
just try-window    # the real approval window, with a made-up secret
just --list        # the rest
```

[ARCHITECTURE.md](ARCHITECTURE.md) shows how the parts fit together, [docs/protocol.md](docs/protocol.md) how they talk, and [CONTRIBUTING.md](CONTRIBUTING.md) covers setup and releases.

## License

[MIT](LICENSE)
