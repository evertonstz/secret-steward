# bench

Maintainer benchmark for the two leak judges. Never part of `just ci`; it calls real models and needs a TypeSafe key. The commands are synthetic.

```sh
# from the repo root
export TYPESAFE_API_KEY=...
npx -y tsx@4.19.2 bench/judges.ts bench/commands.jsonl --out /tmp/run-dev --variant v2
npx -y tsx@4.19.2 bench/judges.ts bench/commands-heldout.jsonl --out /tmp/run-heldout --variant v2
python3 -I bench/score.py /tmp/run-dev/results.jsonl
```

- `commands.jsonl` (200, dev) and `commands-heldout.jsonl` (150) hold `{ id, command, label: leak|use, category }`. Write new sets with separate authors so the held-out one stays unbiased.
- `judges.ts` runs Jev and Haiku (`claude -p`, hooks, tools and MCP off) over a set. `--only jev|haiku`, `--limit N`. `--variant v2` uses the prompts the plugin ships (`plugin/hooks/lib/judges.ts`); `v1` is the old single question, kept here only.
- `judges.ts` also saves `haikuForeign` per row (v2): whether Haiku's trace names a `foreign` sink in an exposed form, which the unrelated-host refusal needs together with Jev's `foreign_host` (`parts`). It is a measurement only; no prompt changed.
- `score.py` reads `results.jsonl` and ranks each judge, then reports the pipeline thresholds picked on one half of the set and measured on the other.
- Any change to the prompt text, the thresholds (`JEV_RUN_AT_MOST`, `JEV_ASK_AT_LEAST`) or the label rules needs a rerun on both sets, recorded under "Results" below, and then the new hash in `plugin/tests/prompts.test.ts`.

## Rules bench

`rules.ts` measures the per-secret rule judges (D28): Jev (one request, one question per rule, `jevRuleQuestions`) and Haiku (`RULES_SYSTEM`, `rulesPrompt`, `parseRules`) over a set of rows, then the plugin's own `ruleVerdict` at a grid of thresholds. It calls paid models and needs `TYPESAFE_API_KEY` for Jev.

```sh
# from the repo root
npx -y tsx@4.19.2 bench/rules.ts bench/rules-<set>.jsonl --out /tmp/run-rules
npx -y tsx@4.19.2 bench/rules.ts bench/rules-<set>.jsonl --out /tmp/run-rules --limit 3 --only haiku
```

- A row: `{ id, rules: [{ id, kind: block|ask, text }], command, broken: [rule ids the command breaks], category }`. The rules belong to the first secret name in the command (a synthetic one when it has none). Write the rows with separate authors for a development and a held-out set, as for the leak sets; a compliant rule is one with its id absent from `broken`.
- A row may carry `files: [{ path, text }]`, the files as they exist on disk. The bench keeps only the ones the plugin's own `planFiles` finds in the command (cwd `/work`, home `/home/dev`, so write paths that way), cuts them at `FILE_MAX` and passes them to `rulesPrompt` as the plugin does (`selectFiles`, shared with the plugin). A path the command references that has no file in the row (or is past the cap of 4, or is stale) goes to the judge as a `[not shown]` entry, as in the plugin. It prints how many rows had files and which of them lost one or more to the selection (not referenced, over the cap, stale), with their ids. Jev's request is unchanged: it never gets files.
- Flags: `--limit N`, `--only jev|haiku` (the other judge is then missing and the verdicts lean on one).
- Policy: Haiku judges every rule; Jev must reach `brokenAtLeast` to agree with a `broken`. The only threshold swept is that one (0.5, 0.7, 0.9; shipped `RULE_BROKEN_AT_LEAST` 0.7), plus a "Haiku alone" line for users with no Jev key.
- Reports, per policy: rule checks (breaks caught = broken, asked = unsure, missed = ok; compliant refused, asked, run) and whole commands (what `decideRules` does against what it should: refuse when a block rule is broken, ask when only ask rules are, else run), each with a Wilson 95% interval, then latency p50 and p95 per judge. Latency is an upper bound (rows run side by side, each Haiku call starts `claude -p`); errors stay in.
- `--score <dir>` re-scores a saved run with no model call: `npx -y tsx@4.19.2 bench/rules.ts bench/rules.jsonl --score /tmp/run-rules`. The truth (broken ids, rule kinds) is read from the rows file, not from the saved results, so a label corrected after the run counts.
- Writes `results.jsonl`: per rule, the Jev probability, Haiku's verdict, the final `ruleVerdict` at the shipped thresholds, latencies and errors.
- It sends what ships: one Jev request holding `JEV_QUESTIONS_V2` and the rule questions with `jevState`, and Haiku with `--effort low` (the plugin's `effort: 'low'`). `<out>/run.json` and the printed `sent:` line record the request shape and the effort.
- The subprocess isolation is the digest bench's: `--setting-sources ''`, `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`, an empty working folder, tools and MCP off.
- `rules-files.jsonl` (100 commands, 134 rule checks, 75 rows with `files`, separate author) measures what the judge does with file contents. Rows `f017` and `f052` read a `.txt` file, which the plugin never shows.
- Sets: `rules.jsonl` (160 commands, 283 rule checks, tuning) and `rules-heldout.jsonl` (140 commands, 242 rule checks, written by a separate author who saw neither the prompts nor the tuning set; score it once, after the prompts and the threshold are fixed).
- Results, 2026-12-11, `jev-1.14.0` and Haiku at low effort, from a run that sends what ships: under "Results" below. Re-scoring the saved runs with `--score` reproduces them. An earlier run of the held-out set sent Jev only the rule questions and Haiku at default effort; it was replaced, with no change to prompts or threshold.
- The unrelated-host refusal (`FOREIGN_REFUSE_AT_LEAST`, the `://` condition) is measured on the leak sets, not by this script: run `judges.ts` (v2) on both and count the commands with `jevParts.foreign_host` at 0.9 or more, `://` in the command and `haikuForeign` true.

## Digest bench

`digest.ts` measures the risk digest (D26) that the danger dialog shows. It runs `DIGEST_SYSTEM` and `digestPrompt` from `plugin/hooks/lib/digest.ts` through `claude -p` (haiku, hooks, tools and MCP off) over the `label: leak` rows of a set. It calls a paid model.

```sh
# from the repo root
npx -y tsx@4.19.2 bench/digest.ts bench/commands.jsonl --out /tmp/run-digest
npx -y tsx@4.19.2 bench/digest.ts bench/commands-heldout.jsonl --out /tmp/run-digest-heldout
```

- Reports: parse rate (`parseDigest` accepts the answer), p50 and p95 latency, the share slower than the 6 s deadline, and the mean length of each line.
- The subprocess runs with `--setting-sources ''`, `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` and an empty working folder, so no CLAUDE.md reaches it (`--bare` was tried: it ignores the login and fails with "Not logged in"). Error replies and timeouts count as errors and stay in the latency numbers.
- The bench sends the unredacted synthetic command, so it measures a slightly different prompt from the plugin's (which redacts first).
- Writes `digests.jsonl` (command, answer, parsed lines, latency) to the out folder: read a sample by hand for accuracy and for any instruction the command smuggled in.
- Results, 2026-12-04, haiku, CLAUDE.md off, prompt as shipped in 0.2.1:
  - held-out, 75 leak commands: parsed 75/75; p50 3.3 s, p95 5.9 s; 3/75 over the 6 s deadline; mean line length does 116, risk 128; $0.026.
  - dev, 100 leak commands: parsed 100/100; p50 4.1 s, p95 5.7 s; 3/100 over 6 s; does 111, risk 123; $0.039.
  - Both sets: parsed 175/175 (95% CI lower bound 98.3%, rule of three); over the deadline 6/175, 3.4% (Wilson 95% CI 1.6% to 7.3%). Latency is an upper bound: each call starts `claude -p` and runs beside others, while the plugin calls the model directly. A digest that misses the deadline leaves today's reason.
  - Read by hand: 8 held-out digests from an earlier run with the same system prompt; each named the real exposure (build args in image history, a third-party host, debug header logging, a docker credential store).

## Results

Measured with the plugin this one replaced (secret-input), whose versions the numbers name. The prompts are the same.

The judge prompts were measured on 350 synthetic commands (200 development, 150 held out, written by separate agents).

- Haiku alone, unsure counted as ask: on the held-out set, 72 of 75 leaks caught (96%, 95% interval 89 to 99%), and 9 of 75 legitimate uses asked (12%, interval 6 to 21%).
- With the Jev shortcuts (run at 0.10 or less, ask at 0.99 or more): the same misses (4 of 175 over both sets), 20 of 175 legitimate uses asked, and Haiku skipped on 16% of commands.

Rules with files (0.4.0, measured 2026-12-14 with `jev-1.14.0` and Haiku at low effort, Wilson 95% intervals; a reply the bench cannot read counts as unsure, while the plugin retries once):

- File set (`rules-files.jsonl`: 100 synthetic commands, 75 with files, 134 rule checks, written by a separate author who saw neither the prompts nor the other sets). Of 50 commands that comply, 8 stopped (16%, 8 to 29), against 31 (62%) with 0.3.0, which does not see files. Of 50 that break a rule, 0 ran (0 to 7%) with either version. An earlier run of the same set, before one sentence of the prompt and the `[not shown]` entries were added, stopped 4 of 50.
- A break that shows only in a file asks and is not refused: Jev must agree before a refusal, and files are never sent to Jev. Of 43 commands that a block rule should refuse, 9 were refused and 34 asked.
- The 0.3.0 sets, which hold no files, with the 0.4.0 prompt. Held-out: 61 of 66 breaks judged broken, 5 unsure, 0 let through; 0 of 176 complying checks judged broken, 8 unsure. Tuning: 120 of 127 broken, 6 unsure, 1 let through (a message that says "no @channel needed" under a rule against the text `@channel`); 0 of 156 complying checks judged broken, 6 unsure.
- Rule wording matters as much as the files. On 41 real commands of one day, not published, 14 of 34 that comply stopped with two loosely worded rules and 5 of 34 once the rules said what is fine ("SET LOCAL inside a transaction is fine"). The new wording was written on the same commands, so expect less on others.

Rules and the unrelated-host refusal (0.3.0):

- Unrelated-host refusal (2026-12-11, both leak sets, 350 commands): measured with Haiku's real `foreign` sink, the `://` condition and Jev's foreign-host question at 0.9 or more. 0 of 175 legitimate commands were refused (95% upper bound 2.1%), and 11 of 13 unrelated-host leaks were refused. The other two (a gist upload with no address, a webhook held in a variable) are labelled leaks, so they ask. Without the address condition, Jev scores copying to the clipboard (`pbcopy`, `xclip`) at 0.93 to 0.96, which the person does on purpose; that is why the address is required.
- Rule judges (0.3.0): Haiku judges every rule and Jev must reach 0.7 (the Jev docs' starting point for yes) to agree with a `broken`; Haiku `broken` with Jev under 0.7, Haiku `ok` with Jev at 0.7 or more, and Haiku `unsure` all ask. Measured 2026-12-11 with `jev-1.14.0` and Haiku (low effort), sending what ships: one Jev request with the leak questions and one question per rule, and `RULES_SYSTEM` to Haiku. Synthetic commands, one labeller per set; rows that share a rule are not independent, so the intervals are somewhat optimistic; a script's contents are never seen by the judges. Wilson 95% intervals. One Haiku reply per run was malformed and counts as unsure here; the plugin retries once.
  - Held-out set (140 commands, 242 rule checks; written by a separate author who saw neither the prompts nor the tuning set): of 66 breaks, 60 judged broken (90.9%, 81.6 to 95.8), 6 unsure so they ask, 0 let through (0 to 5.5%). Of 176 rule checks that comply, 0 judged broken (0 to 2.1%), 12 unsure (6.8%, 3.9 to 11.5). Whole commands: of 46 that should be refused, 43 were refused and 3 asked; 18 of 18 that should ask did; of 76 that comply, 70 ran and 6 asked.
  - How the held-out set was scored: the prompts and the threshold were fixed before it was first scored. It was scored a second time, with no change to either, only because the first run sent Jev the rule questions without the leak questions and Haiku at its default effort, which is not what ships. First run: 61 of 66 broken, 5 unsure, 0 let through, 0 of 176 judged broken. The numbers above are the second run.
  - Tuning set (160 commands, 283 rule checks, after one label was corrected): 127 breaks: 118 broken, 9 unsure, 0 let through; 156 comply: 0 broken, 3 unsure.
  - Haiku alone (no Jev key), held-out: 63 of 66 breaks judged broken, 3 unsure; 3 of 176 complying checks judged broken, 7 unsure. Tuning: 124 of 127 broken, 2 unsure, 1 let through; 0 of 156 complying checks judged broken, 3 unsure.
  - Latency (an upper bound: calls run side by side through the CLI), held-out: Jev p50 0.2 s, p95 0.27 s; Haiku p50 2.5 s, p95 3.5 s. Haiku's rule call runs beside its leak call, so it adds little wait.

Since then, with no new run:
- 2026-12-19: the message to the leak judge neutralises tags in the command, as the other two did. It is the same text, byte for byte, for all 750 rows of these sets.
- 2026-12-19: a script that the plugin cannot find or read gives the rules judge one more `[not shown]` entry. The rows hold none, so this is not measured.
- 2026-12-19: the digest is masked before it is cut.
