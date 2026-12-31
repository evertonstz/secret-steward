# How secret-steward works

For anyone who uses it, and for Claude when it helps them. It describes what the installed version does. `<NAME>` is the full name of a secret, such as `GITHUB_TOKEN_x7k2p9`.

- [In short](#in-short)
- [How do I](#how-do-i): add, use, limit, lift a limit, get past a refusal, choose what checks, see the log, update
- [When something stops](#when-something-stops)
- [Reference](#reference): levels, programs, rules, folders, checks, commands, questions, what Claude can do, limits

## In short
A secret has a name that Claude can see and a value that it cannot. Claude writes `GH_TOKEN="$GITHUB_TOKEN_x7k2p9" gh api user`; a signed program on the Mac (the helper) checks the command, asks you when it must, puts the value in, runs the command and hides the value in the output.

Four things limit each secret, and each works on its own:

| Limit | Question it answers |
|---|---|
| Level | When must I touch? |
| Programs | Which programs may use it? |
| Rules | What may a command do with it? |
| Folders | Where may Claude use it? |

Every question about a secret comes in the helper's own window, which grows out of the notch. Some need a click, some your touch; a no is always one click. Only you can make a limit looser, and that always takes a touch. Claude Code may still ask its own question about a command first.

## How do I

### Add a secret
Type `/secret add GITHUB_TOKEN repo scope, for gh`. One window asks when it should want your touch and takes the value. Or let Claude ask: the same window then shows what Claude proposes, with a tick beside each rule you may keep. Never type a value into the chat.

### See and change my secrets
Type `/secret`, or `secret-steward` in a terminal. A window shows every secret with its limits; it is in the Dock while it is open. The description and the programs have an **Edit…** button, the level and the kind of a rule are menus, and **Type a new one…** takes a new value. You can also add a secret, allow a folder and set up checkers there. Each change is then asked about like one from the chat. `/secret list` prints the secrets of this folder in the chat.

### Let any program use a secret
`/secret programs <NAME> any`, then choose "Let any program use it". The level does not change.

### Allow only some programs
`/secret programs <NAME> psql /opt/tools/report`. This replaces the list: name every program that may stay. `/secret programs <NAME>` shows the list now.

### Change when it asks for my touch
`/secret level <NAME> once`, or `no-prompt`, or `always`.

### Change the description or the value
`/secret describe <NAME> what it is for`, and `/secret value <NAME>`. The name stays, so nothing else has to change.

### Set or lift a rule
`/secret rule add <NAME> block never push to main`. `/secret rules <NAME>` shows the rules with their numbers; `/secret rule rm <NAME> 2` deletes rule 2, and `/secret rule kind <NAME> 2 ask` makes it an ask rule.

### Use a secret in another folder
Type `/secret grant <NAME>` there, or `/secret grant <NAME> repo` for all worktrees of the repository. `/secret revoke <NAME>` stops it again. In the folder where a secret was added it always works.

### Run a command that was refused
A rule says "never push to main", and you want this one push anyway. `/secret allow-refused` shows the last refused command and lets exactly that one run, one time, within 10 minutes. Claude then runs it again by itself. The rule stays; if it is refused often, change the rule instead.

### Use a secret in a script
The script does not see the secret by itself: pass it on the same line, `TOKEN="$<NAME>" ./report.sh`. Give the script an ending that says its type (`.sh`, `.py`) and run it by its plain path. The checks then read it, up to 4 scripts for a command (and up to 4 recipe files, below), but only while the secret is open: with "always ask", and before the first touch of "once per session", the window says "Not read" and the script is yours to judge. A script with no ending is never opened, because a key file has none either, and the window says "Not read". The one exception is a task runner's recipe file, by its exact name: for `npm run` (and `npm test`, `start`, `publish`), `pnpm`, `yarn`, `bun run`, `make`, `just` and `task`, the checks get the recipe file of the folder (`package.json`, a `Makefile`, a `justfile`, a `Taskfile.yml`, in any of the spellings the runner takes). For all but a Taskfile they also get the scripts the target runs, so `npm run deploy` is judged by what `deploy` does. What they cannot follow (a Taskfile's tasks, an `include`, a pattern rule, a shell the recipe sets, a recipe in a parent folder) is named as "Not read": `cd` into the folder that holds the recipe. What `npm install` runs, and a program a runner takes from `node_modules/.bin`, are not read.

### Choose what checks my commands
Claude checks through your own Claude Code, with nothing to set up. `/secret checker key jev`, or `secret-steward checker key jev` in a terminal, adds Jev, a service of TypeSafe, as a faster first check: it answers in a fraction of a second, and Claude is asked only about what Jev is not sure of. It needs a key from them. `/secret checkers` shows what is in use. You can have 4 checkers of your own beside them, each with a name of 2 to 24 characters.

A program of your own can check too: `/secret checker add <name> <path>`. It reads one command as JSON and answers with JSON. At first it can only make the window ask you. With `/secret checker trust <name>` it can also clear a command that the built-in checks are not sure about, until its file changes. It never clears one that they call risky.

### Answer from a browser or my phone
`/secret page` opens a page where questions can be answered. In a Rex terminal it opens on the device Rex shows the terminal on, your phone for one; else, or when Rex cannot, in this Mac's browser. The link is not shown, and the page asks nothing until its tab is paired.

The first time, the page offers to add a passkey. Make it in the browser; the Mac window then shows a code. Type it into the page and send it, and add the passkey at the Mac with your finger or your Mac password, in either order, within a minute. Only a page that got the code from you can add one, so type it only into the page `/secret page` opened. After that, each new tab, and a reload, pairs with one Face ID or Touch ID with that passkey, and a question a click can answer is a tap there. While a paired tab has the page open, `/secret page` opens no other one; `/secret page new` does. The page keeps running until the Mac sleeps; after that, `/secret page` again. A question that needs your touch, to open a protected secret for one, still comes to the Mac window.

`/secret place page` asks on the page first; `/secret place mac` asks in the Mac window again. The page answers only what a click may. When no paired tab has the page open, a question comes to the Mac window instead. A Mac with nobody at its screen cannot add a passkey yet: that comes in a later release.

### See what ran
Type `secret-steward log` in a terminal outside Claude Code, and touch. It prints the last 20 commands that used a secret, what was found and what you answered, and which ones you allowed after a refusal. A long command shows its first 6 lines; `secret-steward log --full` shows all that is kept of it, at most 2,000 characters, and `secret-steward log 200` all commands that are kept. At most 200 are kept, encrypted and with the values hidden. One value it cannot hide: that of a secret that stayed locked, as after a no, when somebody typed it straight into the command. No window and no chat shows it.

### Update
Run `brew upgrade evertonstz/secret-steward/secret-steward`, then `secret-steward setup` in a terminal outside Claude, with the same passphrase. Never type the passphrase into Claude or anywhere it can read: it is the key to all your secrets ("How a value is protected"). If you lost it, `secret-steward setup --new-passphrase` starts with a new one, of at least 16 characters; every secret must then be typed again. While `setup` runs, macOS may show one box that asks for your Mac password to open `secret-steward` in the Keychain: choose Always Allow in that one. Choose Deny if a second box appears, or one at any other time: another program can use the same name. Then type `/reload-plugins` in each open session. Setup turns the plugin on for every user of the Mac, but only the one who ran it can store secrets; from 0.7.2 on it refuses a second user. When somebody on the Mac moves to a Team or Enterprise plan of Claude, run setup again: it then turns on Claude Code's built-in guard, which those plans have. Until `setup` has run, the earlier version keeps working. `secret-steward status` shows which version is installed.

### Remove it
`secret-steward uninstall`, then `brew uninstall secret-steward`. In this order: `brew uninstall` alone leaves the program and the plugin in place.

Your secrets and the log stay, so that you can install it again with the same passphrase. To delete them too, delete the item `secret-steward` in Keychain Access and the folder `~/Library/Application Support/secret-steward`. To forget the source, `brew untap evertonstz/secret-steward`.

## When something stops

| You see | It means | What to do |
|---|---|---|
| "Run this command?" with "May leak" or "May break" | A check found a risk | Read the command. "Run it once" or "Don't run it". "Tell Claude what to do instead…" opens a field: Enter sends it and the command does not run, Escape goes back |
| "Not sure", "May not follow", "Could not check" | No check could tell, or one did not answer. The window says why | Read the command yourself |
| "Not read" | A script that no check could read | Read the script yourself. If its name has no ending, give it one. For `npm --prefix`, `pnpm --filter` and the like, run the script from its own folder instead. While a secret is locked no script is read |
| "refused" | The command breaks a block rule, or, when Jev is in use too, sends the value to a host that is not its own service | Let Claude change the command, or `/secret allow-refused` |
| "Nothing changed: nobody answered in time." | The window closed by itself | Run it again |
| A question in Claude Code's own dialog | Claude Code asks about the command itself, for example in auto mode, or because it reads the Keychain by hand | Answer it like any other; the helper's own checks still follow |
| "Nothing changed: you kept it as it was." | The first option was chosen, or the window was closed | Run it again and choose the other option |
| A command that uses a program not on the list is refused | The program list | `/secret programs <NAME>` shows the way to change it |
| "the secret helper is missing, too old, not set up or not signed" | The program on the Mac does not answer | `secret-steward setup` in a terminal |
| `/secret` is missing after setup | A company policy for Claude Code hides the setting that turns the plugin on | `/status` in Claude Code shows which policy counts; ask your administrator |
| "this session runs an older secret-steward plugin" | The helper was updated after this session began | `/reload-plugins` |
| "Rex could not open the page, so it is open in this Mac's browser" | The Rex app does not take actions from this Mac | Use the page on this Mac, or turn on Remote Control in the Rex app's settings and `/secret page` again |
| "No passkey was added: the browser made none" | The browser was cancelled, or cannot make a passkey for this page | Try again, and finish the browser's Face ID or Touch ID |
| "No passkey was added: you said no at the Mac, or the code…" | You said no, a code typed on the page was not the one the Mac showed, or none came within a minute of your yes | Add the passkey again, and type the new code the Mac shows |
| The page says "Lost the helper" | The Mac slept, or the helper was updated or stopped, so the link is gone | `/secret page` again, and pair the new tab |
| `/secret page` opened nothing | A paired tab has the page open already, maybe on another device | Use that tab, or `/secret page new` |
| On the page the yes stays off | The tab is not paired yet, or the question needs your touch | Pair it with your passkey; a touch question waits in the Mac window |

A window closes by itself 1 minute after you last did something in it, and 9 minutes after it opened in any case. That is a no. When several questions wait, they come one after the other, and the window says how many are left.

## Reference

### Levels

| Level | Typed as | What happens |
|---|---|---|
| no prompt | `no-prompt` | Commands run with no touch. A risky one waits for your click. Any program of yours could use the secret through the helper |
| once per session | `once` | The first command waits for a touch, then the secret stays open for this Claude session, and a risky command waits for a click. It locks again when the screen locks and after 30 minutes unused |
| always ask | `always` | Every command waits for a touch, in a window that shows it whole with what the checks found |

A touch is a finger on Touch ID or the Mac password. It turns on only after the whole window was in sight for a second, and for a long command after you read to its end. A click counts only from your mouse or trackpad: no key says yes, and when macOS says that another program pressed the button, the window asks for a touch instead.

### How a value is protected
Every value is encrypted with a key of its own. The level decides where that key is:

| Level | Where the key is | Who can open the value |
|---|---|---|
| no prompt | Beside the value, in the same Keychain entry | The signed helper, alone |
| once per session, always ask | Locked in the Mac's security chip | The signed helper, and only with your finger or Mac password |

Think of a safe. macOS opens it only for the program signed with your key. With "no prompt" the box inside has its key taped to it; with the other two, the security chip holds that key. The key to the safe is made from your passphrase. Whoever knows or guesses it can sign a program of their own that macOS takes for the helper: that program reads the names, the rules and the "no prompt" values, and the others still need your finger. The program carries the certificate, so a guess can be tried offline, quickly: use four or more random words from a password manager, used nowhere else. So "no prompt" rests on the Keychain and your passphrase alone: another program cannot read the value, but it can ask the helper to run a command with it, and only the checks stand in the way. Use it for test values.

Storing a new secret takes a click and no touch, because locking opens nothing: a letter goes into a mailbox without the key.

### Programs
A list of at most 8: bare names (`psql`) or whole paths. With a list, only a plain call of one of them may use the secret: no pipes, no `&&`, no redirection. A list checks the path of a program, not what is in it: a script that Claude can edit is a weak limit.

### Rules
At most 8 for each secret, one line of at most 240 characters. A **block rule** refuses a command that breaks it. An **ask rule** stops it for your OK.

### Folders
A secret works in the folder where it was added and the folders below it. Anywhere else you allow it first.

### Checks
The helper checks every command before a value opens, whoever sent it. That takes about 3 seconds, and up to about 15 when Claude has to judge it, more for a task runner whose recipe runs another one; the same command with the same scripts is not checked twice, unless a check failed or you added a checker of your own. The checks get the command, your rules and the scripts and recipe files it runs that could be read, with every open value hidden first. They can stop a command or warn, never approve one that needs you, and they can be wrong. There are two kinds of checker: a fast first check that gives probabilities (Jev), and a language model as the fallback (Claude), which is always on. With Jev, Jev checks first: what it is sure of is settled without asking Claude, fine or broken, and Claude judges the rest. A block rule refuses when the checker that decides says it is broken; when Jev does not answer, the window asks instead. Without a key for Jev, Claude decides alone. "A model says" in a window is a model's one-line summary of the command, and it can be wrong.

What is checked leaves your Mac: it goes to Anthropic through your Claude Code, on your own plan, where it counts towards your limits (usually up to 3 short questions to Haiku for a command that is not known yet, fewer with Jev), to TypeSafe when Jev has a key, and to a program of yours when you added one.

### Commands

| Command | What it does |
|---|---|
| `/secret` | Opens the window with your secrets |
| `/secret add <BASE_NAME> <what it is for>` | Stores a new secret. The helper adds a suffix to the name |
| `/secret help` | This list, in short |
| `/secret list` | The secrets, and what limits each one |
| `/secret describe <NAME> <what it is for>` | Changes the description, at most 160 characters. With only a name: what it is now |
| `/secret value <NAME>` | Takes a new value under the same name |
| `/secret rm <NAME>` | Deletes the secret, its value and its rules |
| `/secret level <NAME> no-prompt\|once\|always` | When it asks for your touch. With only a name: what is set now |
| `/secret programs <NAME> <program>...` | Only these programs may use it. With only a name: what is set now |
| `/secret programs <NAME> any` | Any program may use it |
| `/secret rules <NAME>` | Its rules, with their numbers |
| `/secret rule add <NAME> block\|ask <text>` | Adds a rule |
| `/secret rule kind <NAME> <id> block\|ask` | Makes a rule a block rule or an ask rule |
| `/secret rule rm <NAME> <id>` | Deletes a rule |
| `/secret grant <NAME> [repo]` | Allows it in this folder, or in all worktrees of this repository |
| `/secret revoke <NAME>` | Stops allowing it in this folder |
| `/secret allow-refused` | Lets the last refused command run one time; the rule stays |
| `/secret log` | Says how to see the log: only a terminal shows it |
| `/secret checkers` | What checks your commands |
| `/secret checker key <name>` | Takes the key of a checker that needs one; today only `jev` |
| `/secret checker add <name> <path>` | Adds a program of yours as a checker |
| `/secret checker trust <name>` | Lets it clear a command too, until its file changes |
| `/secret checker rm <name>` | Removes it; `jev` removes the key |
| `/secret page` | Opens the page where questions can be answered, here or on the device Rex shows this terminal on. None while a paired tab has it open |
| `/secret page new` | Opens the page in another tab, also while a paired one has it open |
| `/secret place mac\|page` | Where questions are asked first. With nothing after it: what each choice does |
| `/secret page forget` | Removes the passkeys that may pair the page |

Older names still work: `edit` is now `describe`, `set` is `value`, `run-once` and `allow` are `allow-refused`.

In a terminal:

| Command | What it does |
|---|---|
| `secret-steward` | Opens the window with your secrets |
| `secret-steward log [count] [--full]` | The last commands that used a secret. It asks for your touch, and refuses inside Claude Code |
| `secret-steward checker key <name>` | Opens the box for a checker's key; today only `jev` |
| `secret-steward status` | The installed version, and whether an update waits |
| `secret-steward setup [--new-passphrase]` | Signs and installs the program. Run it after every install or upgrade |
| `secret-steward uninstall` | Removes the program and the plugin. The secrets stay |

### Questions and their options
The first option changes nothing. Escape picks it.

| Question | Options | A yes needs |
|---|---|---|
| Run this command? | "Don't run it" · "Run it once" · "Run it and keep the secret open" (only in a Claude session) | A touch while the secret is locked, a click when only a risk was found |
| Add the secret? | "Don't add it" · "Store it" | A click |
| Let the refused command run once with it? | "Keep it refused" · "Let it run once" | A touch |
| Use it with no prompt? Ask once per session for it? Always ask for it? | "Keep the level" · "Change the level" | A click for a stricter level, a touch for a looser one |
| Let any program use it? Allow it only with these? | "Keep the programs as they are" · "Let any program use it" · "Allow only the new list" | A click for a shorter list, else a touch |
| Change the description? | "Keep the description" · "Use the new description" | A click |
| Type a new value? | "Keep the value" · "Store the new value" | A touch, for "no prompt" a click |
| Several changes that Claude asks for at once | "Keep all of it as it is" · "Make all these changes" | What the strongest of them needs |
| Add a rule? | "Don't add the rule" · "Add the rule" | A click |
| Make it an ask rule, or a block rule? | "Keep it a block rule" · "Make it an ask rule" · "Keep it an ask rule" · "Make it a block rule" | A touch for an ask rule, a click for a block rule |
| Delete a rule? | "Keep the rule" · "Delete the rule" | A touch |
| Delete the secret? | "Keep the secret" · "Delete the secret and its value" | A touch |
| Allow it here? You choose this folder or all worktrees | "Don't allow it" · "Allow it" | A touch |
| Stop allowing it here? | "Keep it allowed" · "Stop allowing it here" | A click |
| Add a checker? | "Don't add it" · "Add the checker" | A touch |
| Trust the checker? | "Let it only stop commands" · "Trust it" | A touch |
| Remove the checker? | "Keep the checker" · "Remove the checker" | A touch |
| Use Jev with this key? | "Keep it as it is" · "Use this key" | A touch |
| Show the log of commands? | "Don't show it" · "Show it" | A touch |
| Let a passkey answer questions on the page? It shows a code to type into the page | "Don't add it" · "Add the passkey" | A touch |
| Remove the page's passkeys? | "Keep them" · "Remove them" | A click |
| Ask on the page first? | "Keep asking here" · "Ask on the page" | A touch |
| Ask in the Mac window again? | "Keep the page" · "Ask here" | A click |
| Add or remove a lock? No command does this yet | "Keep the locks as they are" · "Add the lock" · "Keep the lock" · "Remove the lock" | A touch |

### What Claude can do
Claude works with names and is never handed a value. What it could still learn is [below](#what-it-does-not-protect-against). Each of its changes asks you first.

| Tool | What it does |
|---|---|
| `request_secret` | Asks for a new secret, with the limits it proposes |
| `list_secrets` | Reads names, descriptions and limits |
| `update_secret` | Proposes a new description, a new value, a stricter level or fewer programs |
| `remove_secret` | Proposes to delete a secret |
| `request_grant` | Asks to use a secret in this folder |
| `add_rule` | Proposes a rule |

Claude cannot make a level or a program list looser, change or delete a rule, run a refused command, change what checks, or read the log. It tells you the command to type.

### What it does not protect against
Someone who knows or guesses your passphrase can sign a program that macOS takes for the helper. A program you approved can misuse the value it gets. A command can turn a value into something that is not recognised, for example by reversing it. The output is searched for the value itself (from 4 bytes on) and its base64, hex and URL forms (from 8 bytes on), not for other credentials in an answer. The repository's threat model has the whole list.
