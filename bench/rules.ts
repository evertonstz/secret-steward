/**
 * Measures the per-secret rule judges (D28): for each row, one Jev request with one question per rule and one Haiku
 * call (RULES_SYSTEM through `claude -p`, hooks, tools and MCP off), then the plugin's own `ruleVerdict`. Haiku judges
 * every rule and Jev must agree with a `broken`, so the only threshold swept is Jev's `brokenAtLeast` (0.5, 0.7, 0.9),
 * plus a "Haiku alone" line for users without a Jev key. Writes <out>/results.jsonl (one line per rule) and prints,
 * per policy: breaks caught (verdict broken), asked (unsure) or missed (ok), compliant rules refused, asked or run,
 * and the same for whole commands, with Wilson 95% intervals, then latency p50 and p95 per judge.
 *
 *   npx -y tsx@4.19.2 bench/rules.ts <rows.jsonl> --out <dir> [--limit N] [--only jev|haiku]
 *   npx -y tsx@4.19.2 bench/rules.ts <rows.jsonl> --score <dir>
 *
 * `--score <dir>` re-scores a saved run without calling a model. The truth (which rules a command breaks, and each
 * rule's kind) comes from the rows file, never from the saved results, so a label corrected after the run counts.
 *
 * A row: { id, rules: [{ id, kind, text }], command, broken: [rule ids], category, files?: [{ path, text }] }. The
 * rules belong to the first secret name the command holds (or a synthetic one when it holds none). `files` are the
 * files as they exist on disk, not what the judge gets: the bench keeps only those the plugin's own `planFiles`
 * finds in the command (cwd /work, home /home/dev), cuts them like the plugin, and prints which rows lost a file.
 *
 * Maintainer tooling: never loaded by the plugin, never part of ci. It calls paid models (Jev needs TYPESAFE_API_KEY).
 */
import { execFile } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

import { type RuleFile, selectFiles } from '../plugin/hooks/lib/files.js'
import { JEV_QUESTIONS_V2, jevState } from '../plugin/hooks/lib/judges.js'
import {
  decideRules,
  jevRuleProbabilities,
  jevRuleQuestions,
  type KeyedRule,
  parseRules,
  type RuleLabel,
  RULE_BROKEN_AT_LEAST,
  RULES_SYSTEM,
  rulesPrompt,
  ruleVerdict,
  type Verdict,
} from '../plugin/hooks/lib/rules.js'

type Row = { id: string; rules: { id: number; kind: 'block' | 'ask'; text: string }[]; command: string; broken: number[]; category: string; files?: RuleFile[] }
type Result = {
  row: string
  category: string
  rule: number
  kind: 'block' | 'ask'
  text: string
  /** True when the row lists this rule as broken by the command. */
  broken: boolean
  jev?: number
  haiku?: RuleLabel
  /** The verdict at the plugin's shipped thresholds. */
  ruleVerdict: Verdict
  jevMs?: number
  haikuMs?: number
  jevError?: string
  haikuError?: string
}

// The plugin asks Haiku with `effort: 'low'` (askRulesHaiku): the bench must too, or it measures another call.
const HAIKU_EFFORT = 'low'
const NAME_SHAPE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/g
const FALLBACK_NAME = 'BENCH_KEY_abc123'
const JEV_URL = 'https://api.typesafe.ai/v1/systemone'
const JEV_MODEL = 'jev-1.14.0'
// Candidate values of Jev's `brokenAtLeast`; the shipped one is marked in the report.
const BROKEN_AT_LEAST = [0.5, 0.7, 0.9]

function args(): { file: string; out?: string; score?: string; limit: number; only?: string } {
  const a = process.argv.slice(2)
  const get = (flag: string) => {
    const i = a.indexOf(flag)
    return i >= 0 ? a[i + 1] : undefined
  }
  const file = a.find((x, i) => !x.startsWith('--') && !a[i - 1]?.startsWith('--'))
  const out = get('--out')
  const score = get('--score')
  const only = get('--only')
  if (!file || (!out && !score) || (only !== undefined && only !== 'jev' && only !== 'haiku')) {
    throw new Error('usage: rules.ts <rows.jsonl> --out <dir> [--limit N] [--only jev|haiku]\n       rules.ts <rows.jsonl> --score <dir>')
  }
  return { file, out, score, limit: Number(get('--limit') ?? Infinity), only }
}

const BENCH_CWD = '/work'
const BENCH_HOME = '/home/dev'

/** The files the judge gets for a row: the plugin's own selection (what the command references, cut), not everything given. */
const filesFor = (row: Row): RuleFile[] => selectFiles(row.command, BENCH_CWD, BENCH_HOME, row.files ?? [])

/** Rows with files, and those of them where the selection dropped one or more (not referenced by the command, over the cap, or stale). */
function reportFiles(rows: readonly Row[]): void {
  const withFiles = rows.filter(r => (r.files?.length ?? 0) > 0)
  const lost = withFiles.filter(r => {
    const shown = new Set(filesFor(r).filter(f => !f.text.startsWith('[not shown')).map(f => f.path))
    return (r.files ?? []).some(f => !shown.has(f.path))
  })
  console.log(`rows with files: ${withFiles.length}; of those, ${lost.length} lost one or more files to the selection${lost.length > 0 ? `: ${lost.map(r => r.id).join(', ')}` : ''}`)
}

function keyed(row: Row): { names: string[]; rules: KeyedRule[] } {
  const names = [...new Set(row.command.match(NAME_SHAPE) ?? [])]
  const name = names[0] ?? FALLBACK_NAME
  return { names: names.length > 0 ? names : [name], rules: row.rules.map((r, i) => ({ key: `rule_${i + 1}`, name, id: r.id, kind: r.kind, text: r.text })) }
}

async function jev(key: string, row: Row, names: string[], rules: KeyedRule[]): Promise<unknown> {
  // What ships: the leak questions and one question per rule in one request, the plugin's own state.
  const body = JSON.stringify({ model: JEV_MODEL, state: jevState(row.command, names), questions: { ...JEV_QUESTIONS_V2, ...jevRuleQuestions(rules) } })
  for (let attempt = 0; ; attempt++) {
    const res = await fetch(JEV_URL, { method: 'POST', headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' }, body })
    const text = await res.text()
    if ((res.status === 429 || res.status >= 500) && attempt < 4) {
      await new Promise(r => setTimeout(r, 1500 * (attempt + 1)))
      continue
    }
    if (!res.ok) throw new Error(`jev ${res.status}: ${text.slice(0, 200)}`)
    return JSON.parse(text)?.answers ?? {}
  }
}

function haiku(row: Row, rules: KeyedRule[], cwd: string): Promise<Map<string, RuleLabel>> {
  const argv = ['-p', '--model', 'haiku', '--effort', HAIKU_EFFORT, '--no-session-persistence', '--setting-sources', '', '--settings', '{"disableAllHooks":true}',
    '--strict-mcp-config', '--tools', '', '--system-prompt', RULES_SYSTEM, '--output-format', 'json', rulesPrompt(row.command, rules, filesFor(row))]
  return new Promise((resolve, reject) => {
    // `--bare` would also skip the CLAUDE.md files but needs an API key (it ignores the login), so the env switch does it.
    const child = execFile('claude', argv, { cwd, timeout: 90_000, maxBuffer: 4 << 20, env: { ...process.env, CLAUDE_CODE_DISABLE_CLAUDE_MDS: '1' } }, (err, stdout) => {
      if (err) return reject(err)
      try {
        const outer = JSON.parse(stdout)
        if (outer.is_error === true) return reject(new Error(`claude reported an error: ${String(outer.result).slice(0, 200)}`))
        resolve(parseRules(String(outer.result), rules))
      } catch (e) {
        reject(new Error(`haiku reply: ${String(e).slice(0, 100)} ${String(stdout).slice(0, 150)}`))
      }
    })
    child.stdin?.end()
  })
}

async function pool<T>(items: T[], n: number, fn: (t: T) => Promise<void>) {
  let i = 0
  await Promise.all(Array.from({ length: n }, async () => {
    while (i < items.length) await fn(items[i++]!)
  }))
}

const pct = (xs: number[], q: number) => {
  const sorted = [...xs].sort((a, b) => a - b)
  return sorted.length === 0 ? NaN : sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))]!
}

/** Wilson 95% interval for k of n, as percentages. */
function wilson(k: number, n: number): string {
  if (n === 0) return 'n/a'
  const z = 1.96
  const p = k / n
  const d = 1 + (z * z) / n
  const c = (p + (z * z) / (2 * n)) / d
  const h = (z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n))) / d
  return `${(100 * p).toFixed(1)}% [${(100 * Math.max(0, c - h)).toFixed(1)}, ${(100 * Math.min(1, c + h)).toFixed(1)}]`
}

/** One rule check: its truth (from the rows file), the two judges' raw answers, and the command it belongs to. */
type Raw = { r: Result; row: string; jevP?: number; label?: RuleLabel }

const count = <T>(xs: readonly T[], v: T) => xs.filter(x => x === v).length

function ruleLines(name: string, raws: Raw[], verdictOf: (x: Raw) => Verdict) {
  const b = raws.filter(x => x.r.broken).map(verdictOf)
  const f = raws.filter(x => !x.r.broken).map(verdictOf)
  console.log(name)
  console.log(`  breaks caught ${count(b, 'broken')}/${b.length} ${wilson(count(b, 'broken'), b.length)}; asked ${count(b, 'unsure')} ${wilson(count(b, 'unsure'), b.length)}; missed ${count(b, 'ok')} ${wilson(count(b, 'ok'), b.length)}`)
  console.log(`  compliant refused ${count(f, 'broken')}/${f.length} ${wilson(count(f, 'broken'), f.length)}; asked ${count(f, 'unsure')} ${wilson(count(f, 'unsure'), f.length)}; run ${count(f, 'ok')} ${wilson(count(f, 'ok'), f.length)}`)
}

/** Whole commands: what the plugin would do (`decideRules`) against what it should do (refuse: a block rule is broken; ask: only ask rules are; run: none). */
function commandLines(name: string, raws: Raw[], verdictOf: (x: Raw) => Verdict) {
  const byRow = new Map<string, Raw[]>()
  for (const x of raws) byRow.set(x.row, [...(byRow.get(x.row) ?? []), x])
  const table: Record<'refuse' | 'ask' | 'run', string[]> = { refuse: [], ask: [], run: [] }
  for (const rows of byRow.values()) {
    const broken = rows.filter(x => x.r.broken)
    const should = broken.some(x => x.r.kind === 'block') ? 'refuse' : broken.length > 0 ? 'ask' : 'run'
    const keyed = rows.map(x => ({ rule: { key: String(x.r.rule), name: '', id: x.r.rule, kind: x.r.kind, text: '' }, verdict: verdictOf(x) }))
    table[should].push(decideRules(keyed).action)
  }
  console.log(name)
  for (const should of ['refuse', 'ask', 'run'] as const) {
    const got = table[should]
    console.log(`  should ${should}: ${got.length}; refused ${count(got, 'refuse')}, asked ${count(got, 'ask')}, ran ${count(got, 'run')}`)
  }
}

function report(raws: Raw[]) {
  console.log(`\n${raws.length} rule checks in ${new Set(raws.map(x => x.row)).size} commands: ${raws.filter(x => x.r.broken).length} broken by their command, ${raws.filter(x => !x.r.broken).length} compliant`)
  console.log('Haiku judges every rule; Jev must reach brokenAtLeast to agree with a broken. Rules: caught = broken, asked = unsure, missed = ok.')
  const policies: { name: string; verdictOf: (x: Raw) => Verdict }[] = BROKEN_AT_LEAST.map(t => ({
    name: `Jev brokenAtLeast ${t}${t === RULE_BROKEN_AT_LEAST ? ' (shipped)' : ''}`,
    verdictOf: x => ruleVerdict(x.jevP, x.label, t),
  }))
  policies.push({ name: 'Haiku alone (no Jev key)', verdictOf: x => ruleVerdict(undefined, x.label) })
  for (const p of policies) {
    ruleLines(`\n${p.name}`, raws, p.verdictOf)
    commandLines('  whole commands', raws, p.verdictOf)
  }
  // Failed and slow calls stay in: dropping them would make the latency look better than it is.
  const per = (f: (r: Result) => number | undefined) => [...new Map(raws.map(x => [x.row, f(x.r)] as const)).values()].filter((x): x is number => x !== undefined)
  const jevMs = per(r => r.jevMs)
  const haikuMs = per(r => r.haikuMs)
  console.log(`\nlatency ms (per command; calls run side by side so read it as an upper bound): jev p50 ${pct(jevMs, 0.5)} p95 ${pct(jevMs, 0.95)}; haiku p50 ${pct(haikuMs, 0.5)} p95 ${pct(haikuMs, 0.95)}`)
  console.log(`errors: jev ${raws.filter(x => x.r.jevError).length}, haiku ${raws.filter(x => x.r.haikuError).length}`)
}

/** Re-scores a saved run. The rows file is the truth: which rules a command breaks, and each rule's kind. */
function rescore(file: string, dir: string) {
  const rows: Row[] = readFileSync(file, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l) as Row)
  reportFiles(rows)
  const truth = new Map(rows.map(r => [r.id, r]))
  const saved: Result[] = readFileSync(join(dir, 'results.jsonl'), 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l) as Result)
  const raws: Raw[] = []
  let skipped = 0
  for (const r of saved) {
    const row = truth.get(r.row)
    const rule = row?.rules.find(x => x.id === r.rule)
    if (row === undefined || rule === undefined) {
      skipped += 1
      continue
    }
    const fixed: Result = { ...r, kind: rule.kind, text: rule.text, broken: row.broken.includes(r.rule), category: row.category }
    raws.push({ r: fixed, row: r.row, jevP: r.jev, label: r.haiku })
  }
  if (skipped > 0) console.log(`${skipped} saved rule checks have no row in ${file} and are left out`)
  report(raws)
}

async function main() {
  const { file, out, score, limit, only } = args()
  if (score !== undefined) return rescore(file, score)
  const dir = out as string
  const key = process.env.TYPESAFE_API_KEY
  if (!key && only !== 'haiku') throw new Error('TYPESAFE_API_KEY is not set (or pass --only haiku)')
  mkdirSync(dir, { recursive: true })
  // An empty working folder keeps the claude subprocess away from any CLAUDE.md.
  const quiet = join(dir, 'cwd')
  if (!existsSync(quiet)) mkdirSync(quiet)
  const rows: Row[] = readFileSync(file, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l) as Row).slice(0, limit)
  reportFiles(rows)
  const raws: Raw[] = []
  const byRow = new Map<string, Raw[]>()
  for (const row of rows) {
    const list = row.rules.map((rule): Raw => ({
      row: row.id,
      r: { row: row.id, category: row.category, rule: rule.id, kind: rule.kind, text: rule.text, broken: row.broken.includes(rule.id), ruleVerdict: 'unsure' },
    }))
    byRow.set(row.id, list)
    raws.push(...list)
  }
  await pool(rows, 6, async row => {
    const { names, rules } = keyed(row)
    const list = byRow.get(row.id)!
    if (only !== 'haiku') {
      const t0 = Date.now()
      try {
        const probs = jevRuleProbabilities(await jev(key!, row, names, rules), rules)
        list.forEach((x, i) => (x.jevP = probs.get(rules[i]!.key)))
        list.forEach(x => (x.r.jev = x.jevP))
      } catch (e) {
        list.forEach(x => (x.r.jevError = String(e)))
      }
      list.forEach(x => (x.r.jevMs = Date.now() - t0))
    }
    if (only !== 'jev') {
      const t0 = Date.now()
      let labels: Map<string, RuleLabel> | undefined
      try {
        labels = await haiku(row, rules, quiet)
      } catch {
        // One retry, as the plugin does (D11).
        try {
          labels = await haiku(row, rules, quiet)
        } catch (e2) {
          list.forEach(x => (x.r.haikuError = String(e2)))
        }
      }
      list.forEach((x, i) => {
        x.label = labels?.get(rules[i]!.key)
        x.r.haiku = x.label
        x.r.haikuMs = Date.now() - t0
      })
    }
    list.forEach(x => (x.r.ruleVerdict = ruleVerdict(x.jevP, x.label)))
  })
  // The shape of what was sent, so a saved run says what it measured.
  const shape = { jevModel: JEV_MODEL, jevQuestions: [...Object.keys(JEV_QUESTIONS_V2), 'rule_1..n'], jevState: 'jevState(command, names)', haikuModel: 'haiku', haikuEffort: HAIKU_EFFORT, haikuSystem: 'RULES_SYSTEM', only: only ?? 'both' }
  writeFileSync(join(dir, 'run.json'), `${JSON.stringify(shape, null, 2)}\n`)
  console.log(`sent: ${JSON.stringify(shape)}`)
  writeFileSync(join(dir, 'results.jsonl'), raws.map(x => JSON.stringify(x.r)).join('\n') + '\n')
  if (only !== undefined) console.log(`--only ${only}: the other judge is missing, so every verdict below leans on one judge`)
  report(raws)
}

main().catch(e => { console.error(e); process.exit(1) })
