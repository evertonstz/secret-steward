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
- Any change to the prompt text, the thresholds (`JEV_RUN_AT_MOST`, `JEV_ASK_AT_LEAST`) or the label rules needs a rerun on both sets, recorded in the README.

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
- Results, 2026-12-11, `jev-1.14.0` and Haiku at low effort, from a run that sends what ships: in `README.md`, Benchmark. Re-scoring the saved runs with `--score` reproduces them. An earlier run of the held-out set sent Jev only the rule questions and Haiku at default effort; it was replaced, with no change to prompts or threshold, and the README says so.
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
