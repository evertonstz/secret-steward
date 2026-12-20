# Questions, commands and answers

How this project talks to the person. Read it before you add or change a question in the chat, a `/secret` command, or an answer of either. The helper's own window has its rules in `.claude/rules/mac.md`.

## Should there be a question?
Ask only when the answer changes something the person would miss or could not undo. Too many questions train people to press Enter. `/secret rule add` asks nothing when the person types it: it can only make a secret stricter.

## The shape
```
Let any program use SHOP_KEY_a1b2c3?

Now: only with psql
After: any program. Level stays no prompt: commands run with no touch

❯ 1. Keep the programs as they are
  2. Let any program use it
```

1. **One question, one subject.** Never offer a second change in the same question. A question about programs that also offered a new level made its reader think they were changing the fingerprint.
2. **The first line is the whole question.** It names the secret and says what will happen, in the words of the person: "Let any program use X?", not "Change X?" and never "Are you sure?" or "Go ahead?".
3. **Then the facts, one per line, each with a label.** For a change: `Now:` and `After:`. Say what is replaced or lost, and what still protects the secret. No paragraph, and an empty line between long items such as rules.
4. **Each option says what it does**, and can be understood without the question: "Keep the level", "Let any program use it". Never Yes, No, OK, Cancel or "Change it".
5. **The first option changes nothing.** It is the one that Enter picks. No option says "always" in the sense of "do not ask again".
6. **Mark what Claude wrote.** Its text stands in quotes with "(from Claude)", or under one line that says all of it is Claude's. Text of others goes through `visible`.
7. **A question can stand far from what it is about**, because other calls are drawn between them. It gives the main reason itself.

## Words
One word for each thing, in questions, answers, `/secret list`, the guide and the notes to Claude.

| Say | Not |
|---|---|
| no prompt, once per session, always ask | open, session, always (names in the code and the protocol) |
| touch | fingerprint, authentication, unlock |
| block rule, ask rule | hard rule, soft rule |
| allowed in this folder | granted, scoped |

Names of judges and models (Haiku, Jev) are for the log, never for a question.

## Answers
1. **Say what changed**, as it is now: "SHOP_KEY_a1b2c3 may be used with any program."
2. **When nothing changed, say why**: the person kept it, the touch was declined, nobody answered, or it was like that already.
3. **Give the next command whole**, with the real name in it, ready to paste.
4. **Speak to the reader.** The person reads "you" and `/secret list`. Claude reads "the person" and `list_secrets`. One text for both is wrong for one of them.

## Commands
1. A command with a missing argument shows what is set now and the exact commands that change it, not only a usage line.
2. Command names are verbs or nouns that cannot be taken for each other. A renamed command keeps its old name working.
3. A command that would do nothing says so and asks nothing.

## Before you commit
- [ ] Read the question without the code: what happens on Enter, and on each option?
- [ ] See it drawn in a real terminal, also with the longest name and text.
- [ ] Tests for the "no" answers: kept, dismissed, declined, timed out.
- [ ] The labels are in `LABELS`, and the guide shows them. A test compares the two.

## Where this comes from
Nielsen Norman Group on [confirmation dialogs](https://www.nngroup.com/articles/confirmation-dialog/), and the [Command Line Interface Guidelines](https://clig.dev/). The examples are from this project's own mistakes.
