# Questions, commands and answers

How this project talks to the person. Read it before you add or change a question, a `/secret` command, or an answer of either. Every question is asked by the helper, in its window (D77); the chat asks nothing. How the window draws is in `.claude/rules/mac.md`.

## Should there be a question?
Ask only when the answer changes something the person would miss or could not undo. Too many questions train people to say yes without reading.

## How to add one
Write a function in `crates/steward-core/src/asks.rs` that returns a `Question`, and add it to `examples()` there. Nothing else changes: each place draws the parts, and the shared tests and the comparison with the guide run on every example.

The question names its **effect**, never the yes it needs. One table maps the effect:

| Effect | A yes is |
|---|---|
| `Harmless`: nothing gets less protected | a click |
| `Opens`, `Weakens`, `Final` (cannot be undone) | a touch |

The service then asks with `ask_click` or `ask_touch`; they give different types, so the wrong one does not compile. When you are not sure which effect it is, it is not `Harmless`.

## The shape
```
Let any program use SHOP_KEY_a1b2c3?

Now: only with psql
After: any program. Level stays no prompt: commands run with no touch

[ Keep the programs as they are ]   Touch ID to change it
```

1. **One question, one subject.** Never offer a second change in the same question. A question about programs that also offered a new level made its reader think they were changing the fingerprint.
2. **The first line is the whole question.** It names the secret and says what will happen, in the words of the person: "Let any program use X?", not "Change X?" and never "Are you sure?" or "Go ahead?".
3. **Then the facts, one per line, each with a label.** For a change: `Now:` and `After:`. Say what is replaced or lost, and what still protects the secret. No paragraph, and an empty line between long items such as rules.
4. **Each option says what it does**, and can be understood without the question: "Keep the level", "Let any program use it". Never Yes, No, OK, Cancel or "Change it".
5. **The first option changes nothing.** Escape picks it, and no key picks the other. No option says "always" in the sense of "do not ask again".
6. **Mark what Claude wrote.** The title begins with "Claude asks:", and a fact that holds Claude's words has `claude` set. Text of others is drawn through `visible`.
7. **A question stands alone.** Its window covers the chat, and several can wait in line. It gives the main reason itself.

## Words
One word for each thing, in questions, answers, `/secret list`, the guide and the notes to Claude.

| Say | Not |
|---|---|
| no prompt, once per session, always ask | open, session, always (names in the code and the protocol) |
| touch | fingerprint, authentication, unlock |
| block rule, ask rule | hard rule, soft rule |
| allowed in this folder | granted, scoped |

A finding says what was found, not which model found it. Only an outside checker is named: the person added it.

## Answers
1. **Say what changed**, as it is now: "SHOP_KEY_a1b2c3 may be used with any program."
2. **When nothing changed, say why**: the person kept it, nobody answered, or it was like that already.
3. **Give the next command whole**, with the real name in it, ready to paste.
4. **Speak to the reader.** The person reads "you" and `/secret list`. Claude reads "the person" and `list_secrets`. One text for both is wrong for one of them.

## Commands
1. A command with a missing argument shows what is set now and the exact commands that change it, not only a usage line.
2. Command names are verbs or nouns that cannot be taken for each other. A renamed command keeps its old name working.
3. A command that would do nothing says so and asks nothing.

## Before you commit
- [ ] Read the question without the code: what happens on Escape, and on each option?
- [ ] See it drawn: `cargo run -p steward-mac --example window -- "<name of the example>"`, also with the longest name and text.
- [ ] Tests for the "no" answers: kept, closed, a click where a touch is needed, timed out.
- [ ] The guide shows both options and what a yes needs. A test looks for the options.

## Where this comes from
Nielsen Norman Group on [confirmation dialogs](https://www.nngroup.com/articles/confirmation-dialog/), and the [Command Line Interface Guidelines](https://clig.dev/). The examples are from this project's own mistakes.
