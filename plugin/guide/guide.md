# How secret-steward works

For anyone who uses it, and for Claude when it helps them. It describes what the installed version does. `<NAME>` is the full name of a secret, such as `GITHUB_TOKEN_x7k2p9`.

- [In short](#in-short)
- [How do I](#how-do-i): add, use, limit, lift a limit, get past a refusal, update
- [When something stops](#when-something-stops)
- [Reference](#reference): levels, programs, rules, folders, commands, questions, what Claude can do, limits

## In short
A secret has a name that Claude can see and a value that it cannot. Claude writes `GH_TOKEN="$GITHUB_TOKEN_x7k2p9" gh api user`; a signed program on the Mac (the helper) asks you when it must, puts the value in, runs the command and hides the value in the output.

Four things limit each secret, and each works on its own:

| Limit | Question it answers |
|---|---|
| Level | When must I touch? |
| Programs | Which programs may use it? |
| Rules | What may a command do with it? |
| Folders | Where may Claude use it? |

Only you can make a limit looser: you type the command, answer the question and touch.

## How do I

### Add a secret
Type `/secret add GITHUB_TOKEN repo scope, for gh`, choose when it asks for your touch, and type the value into the helper's window. Or let Claude ask: its request stands in a box with everything it proposes, and you choose "Type the value, keep these rules", "Type the value, without rules" or "Don't add". Never type a value into the chat.

### See my secrets
`/secret list` shows the secrets that work in this folder with their limits, and the names of the others.

### Let any program use a secret
`/secret programs <NAME> any`, then choose "Let any program use it". The level does not change. With "no prompt" nothing then asks you before a command gets the value: the AI checks read what Claude runs, and another program on your Mac can ask the helper without them. Consider `/secret level <NAME> always`.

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
`/secret run-once` shows the last refused command and lets exactly that one run, one time, within 10 minutes. If it is refused often, change the rule instead.

### Use a secret in a script
The script does not see the secret by itself: pass it on the same line, `TOKEN="$<NAME>" ./report.sh`. Give the script an ending that says its type (`.sh`, `.py`) and run it by its plain path. The rules check then reads it. A script with no ending is never opened, because a key file has none either, and the red box says "Not read".

### Update
Run `brew upgrade evertonstz/secret-steward/secret-steward`, then `secret-steward setup` in a terminal outside Claude, with the same passphrase. While `setup` runs, macOS may show one box that asks for your Mac password to open `secret-steward` in the Keychain: choose Always Allow in that one. Choose Deny if a second box appears, or one at any other time: another program can use the same name. Then type `/reload-plugins` in each open session. Until `setup` has run, the earlier version keeps working. `secret-steward status` shows which version is installed.

### Remove it
`secret-steward uninstall`, then `brew uninstall secret-steward`. The stored secrets stay in the Keychain item `secret-steward`.

## When something stops

| You see | It means | What to do |
|---|---|---|
| A red box and "Run this command?" | A check found a risk, or could not tell. The box says why | Read the command. "Run it once" or "Don't run it"; you can also type what Claude should do instead |
| "Could not check 1 rule", "Not read" | The check did not see a script | Read the script yourself, or give it an ending |
| "refused" | The command breaks a block rule, or sends the value to a host that is not its own service | Let Claude change the command, or `/secret run-once` |
| "Nothing changed: you kept it as it was." | The first option was chosen, or the question was closed | Run it again and choose the other option |
| "Nothing changed: the touch was declined." | The chat said yes, the window said no | Run it again and touch |
| A command that uses a program not on the list is refused | The program list | `/secret programs <NAME>` shows the way to change it |
| "the secret helper is missing, too old, not set up or not signed" | The program on the Mac does not answer | `secret-steward setup` in a terminal |
| "this session runs an older secret-steward plugin" | The helper was updated after this session began | `/reload-plugins` |

A question that nobody answers is a no: after 1 minute in the helper's window, after 5 minutes when it waits for a value.

## Reference

### Levels

| Level | Typed as | What happens |
|---|---|---|
| no prompt | `no-prompt` | Commands run with no touch. Any program of yours could use the secret through the helper |
| once per session | `once` | The first command waits for a touch, then the secret stays open for this Claude session. It locks again when the screen locks and after 30 minutes unused |
| always ask | `always` | Every command waits for a touch, in a window that shows it whole. What the checks found stands in that window |

A touch is a finger on Touch ID or the Mac password. It turns on only after the whole window was in sight for a second, and for a long command after you read to its end.

### Programs
A list of at most 8: bare names (`psql`) or whole paths. With a list, only a plain call of one of them may use the secret: no pipes, no `&&`, no redirection. A list checks the path of a program, not what is in it: a script that Claude can edit is a weak limit.

### Rules
At most 8 for each secret, one line of at most 240 characters. A **block rule** refuses a command that breaks it. An **ask rule** stops it for your OK. AI checks read the command, and the scripts it runs where they can. They can stop a command or warn, never approve one, and they can be wrong.

### Folders
A secret works in the folder where it was added and the folders below it. Anywhere else you allow it first.

### Commands

| Command | What it does |
|---|---|
| `/secret add <BASE_NAME> <what it is for>` | Stores a new secret. The plugin adds a suffix to the name |
| `/secret list` | The secrets, and what limits each one |
| `/secret log [n]` | The last decisions, without values. At most 200 are kept |
| `/secret describe <NAME> <what it is for>` | Changes the description, at most 160 characters |
| `/secret value <NAME>` | Takes a new value under the same name |
| `/secret rm <NAME>` | Deletes the secret, its value and its rules |
| `/secret level <NAME> no-prompt\|once\|always` | When it asks for your touch. With only a name: what is set now |
| `/secret programs <NAME> <program>...` | Only these programs may use it. With only a name: what is set now |
| `/secret programs <NAME> any` | Any program may use it |
| `/secret rules <NAME>` | Its rules, with their numbers |
| `/secret rule add <NAME> block\|ask <text>` | Adds a rule. The only change that asks nothing when you type it |
| `/secret rule kind <NAME> <id> block\|ask` | Makes a rule a block rule or an ask rule |
| `/secret rule rm <NAME> <id>` | Deletes a rule |
| `/secret grant <NAME> [repo]` | Allows it in this folder, or in all worktrees of this repository |
| `/secret revoke <NAME>` | Stops allowing it in this folder |
| `/secret run-once` | Lets the last refused command run one time |

Older names still work: `edit` is now `describe`, `set` is `value`, `allow` is `run-once`.

### Questions and their options
The first option changes nothing. Enter picks it.

| Question | Options |
|---|---|
| Add the secret? | "Don't add" · "Type the value" · "Type the value, keep these rules" · "Type the value, without rules" |
| When should it ask for your touch? | "Don't add" · "Once per session" · "Always ask" · "No prompt" |
| Change when it asks for your touch? | "Keep the level" · "Change the level" |
| Let any program use it? Allow it only with these? | "Keep the programs as they are" · "Let any program use it" · "Allow only the new list" |
| Change the description? | "Keep the description" · "Use the new description" |
| Type a new value? | "Keep the value" · "Type a new value" |
| Several changes that Claude asks for at once | "Keep all of it as it is" · "Make all these changes" |
| Add a rule? | "Don't add the rule" · "Add the rule" |
| Make it an ask rule, or a block rule? | "Keep it a block rule" · "Make it an ask rule" · "Keep it an ask rule" · "Make it a block rule" |
| Delete a rule? | "Keep the rule" · "Delete the rule" |
| Delete the secret? | "Keep the secret" · "Delete the secret and its value" |
| Allow it in this folder, here, or in all worktrees of this repo? | "Don't allow" · "Allow in this folder" · "Allow in all worktrees of this repo" |
| Stop allowing it here? | "Keep it allowed" · "Stop allowing it here" |
| Let the refused command run once? | "Keep it refused" · "Run it once" |
| Run this command? | "Don't run it" · "Run it once" |

### What Claude can do
Claude never sees a value. Each of its changes asks you first.

| Tool | What it does |
|---|---|
| `request_secret` | Asks for a new secret, with the limits it proposes |
| `list_secrets` | Reads names, descriptions and limits |
| `update_secret` | Proposes a new description, a new value, a stricter level or fewer programs |
| `remove_secret` | Proposes to delete a secret |
| `request_grant` | Asks to use a secret in this folder |
| `add_rule` | Proposes a rule |

Claude cannot make a level or a program list looser, change or delete a rule, or run a refused command. It tells you the command to type.

### What it does not protect against
A program you approved can misuse the value it gets. The output is searched for the value itself (from 4 bytes on) and its base64, hex and URL forms (from 8 bytes on), not for other credentials in an answer. The repository's threat model has the whole list.
