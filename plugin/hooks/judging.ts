// Asks the judges about one command: Jev, Haiku, the rules judge with its files, and the digest (D8, D28).
import { afterHaiku, afterJev } from './lib/decide.js'
import { cutDigest, type Digest, DIGEST_SYSTEM, digestLines, digestPrompt, parseDigest } from './lib/digest.js'
import { assembleFiles, cutFile, FILE_BYTES_MAX, type FilePlan, isSourcePath, planFiles, type RuleFile, type Unread, unreadOf, UNRESOLVED } from './lib/files.js'
import { HAIKU_SYSTEM_V2, haikuPrompt, JEV_QUESTIONS_V2, jevState, type Label, parseHaiku, parseJev } from './lib/judges.js'
import type { RuleLog } from './lib/log.js'
import type { Secret } from './lib/registry.js'
import { decideRules, fingerprint, FOREIGN_REFUSE_AT_LEAST, foreignRefusal, jevForeign, jevRuleProbabilities, jevRuleQuestions, type KeyedRule, parseRules, type Refusal, type RuleLabel, RULES_SYSTEM, rulesOf, rulesPrompt, ruleUnclear, ruleVerdict, type Verdict as RuleVerdict } from './lib/rules.js'
import { type $, apiKey, logQuietly, message, omitUndefined, session, twice, withDeadline } from './engine.js'
import { maskedModelText, maskTry } from './steward.js'

type Verdict = 'run' | 'ask'

const JEV_DEADLINE_MS = 4000
const HAIKU_DEADLINE_MS = 20_000
const DIGEST_DEADLINE_MS = 6000
/** All the reads of the files a command runs, together. */
const FILES_DEADLINE_MS = 2000

/** One Jev request: the leak questions and, when the command's secrets have rules, one question per rule. Returns the raw answers once the leak questions parse. */
async function askJev($: $, command: string, names: readonly string[], key: string, rules: readonly KeyedRule[]): Promise<unknown> {
  const state = jevState(await $.session.redact(command), names)
  const response = await withDeadline(
    $,
    JEV_DEADLINE_MS,
    'Jev',
    $.http.fetch(session.config.baseUrl, {
      method: 'POST',
      headers: { authorization: `Bearer ${key}`, 'content-type': 'application/json' },
      body: JSON.stringify({ model: session.config.jevModel, state, questions: { ...JEV_QUESTIONS_V2, ...jevRuleQuestions(rules) } }),
    }),
  )
  if (!response.ok) throw new Error(`Jev answered ${response.status}`)
  const answers = (JSON.parse(response.text) as { answers?: unknown }).answers
  parseJev(answers)
  return answers
}

/** Jev's answers, or undefined without a key or after two failures (Haiku then judges alone). */
async function jevAnswers($: $, command: string, names: readonly string[], rules: readonly KeyedRule[]): Promise<unknown> {
  const key = await apiKey($)
  if (key === undefined) return undefined
  try {
    return await twice(() => askJev($, command, names, key, rules))
  } catch (error) {
    logQuietly($, `Jev failed, using Haiku: ${message(error)}`)
    return undefined
  }
}

async function askHaiku($: $, command: string, names: readonly string[]): Promise<{ label: Label; text: string }> {
  const r = await $.model.complete({
    model: session.config.judgeModel,
    system: HAIKU_SYSTEM_V2,
    prompt: haikuPrompt(await $.session.redact(command), names),
    maxTokens: 600,
    effort: 'low',
    timeoutMs: HAIKU_DEADLINE_MS,
  })
  if (!r.isAnswered) throw new Error('Haiku did not answer')
  return { label: parseHaiku(r.text), text: r.text }
}

async function askRulesHaiku($: $, command: string, rules: readonly KeyedRule[], files: readonly RuleFile[]): Promise<Map<string, RuleLabel>> {
  const r = await $.model.complete({
    model: session.config.judgeModel,
    system: RULES_SYSTEM,
    prompt: rulesPrompt(await $.session.redact(command), rules, files),
    // Up to 8 rules, each quoting the part of a long command it judged: 600 could cut the JSON.
    maxTokens: 1500,
    effort: 'low',
    timeoutMs: HAIKU_DEADLINE_MS,
  })
  if (!r.isAnswered) throw new Error('Haiku did not answer the rules')
  return parseRules(r.text, rules)
}

// One shot, no retry: the dialog waits at most the deadline (the model timeout plus 1 s for redact and the masking). Any failure is no digest.
export async function askDigest($: $, command: string, names: readonly string[]): Promise<Digest | undefined> {
  try {
    return await withDeadline($, DIGEST_DEADLINE_MS + 1000, 'digest', digestFor($, command, names))
  } catch (error) {
    logQuietly($, `digest failed: ${message(error)}`)
    return undefined
  }
}

async function digestFor($: $, command: string, names: readonly string[]): Promise<Digest | undefined> {
  const r = await $.model.complete({
    model: session.config.judgeModel,
    system: DIGEST_SYSTEM,
    prompt: digestPrompt(await $.session.redact(command), names),
    // Room for two long lines of ordinary text (LINE_MAX in digest.ts). An answer cut short at worst drops the digest.
    maxTokens: 600,
    effort: 'low',
    timeoutMs: DIGEST_DEADLINE_MS,
  })
  if (!r.isAnswered) throw new Error('digest not answered')
  // The lines are cleaned (white space, zero-width characters) and masked again after the first masking: a value that only
  // shows once the text is cleaned is caught by the second pass.
  const first = parseDigest(await maskedModelText($, names, r.text))
  if (first === undefined) return undefined
  const masked = parseDigest(await maskedModelText($, names, digestLines(first)))
  return masked && cutDigest(masked)
}

type Judged = { verdict: Verdict; jev?: number; haiku?: string; why?: string; foreignP?: number }

/** The leak judge (D8): Jev, then Haiku when Jev is not sure. `foreignP` (Jev's `foreign_host`) is set only for the unrelated-host refusal, which needs both judges. */
async function leakJudge($: $, command: string, names: readonly string[], answers: unknown): Promise<Judged> {
  let jev: number | undefined
  let jevAsk = false
  // Jev alone is sure of a leak at 0.99, but a refusal needs Haiku's trace too, so a clear unrelated-host reading still asks Haiku.
  let wantTrace = false
  if (answers !== undefined) {
    jev = parseJev(answers)
    const step = afterJev(jev)
    if (step === 'run') return { verdict: 'run', jev, why: 'Jev: clear use' }
    wantTrace = (jevForeign(answers) ?? 0) >= FOREIGN_REFUSE_AT_LEAST && command.includes('://')
    jevAsk = step === 'ask'
    if (jevAsk && !wantTrace) return { verdict: 'ask', jev, why: 'Jev: clear leak' }
  }
  try {
    const h = await twice(() => askHaiku($, command, names))
    const foreignP = foreignRefusal(command, jevForeign(answers), h.text) ? jevForeign(answers) : undefined
    if (jevAsk) return omitUndefined({ verdict: 'ask' as const, jev, haiku: h.label, why: 'Jev: clear leak', foreignP })
    return omitUndefined({ verdict: afterHaiku(h.label), jev, haiku: h.label, why: `Haiku: ${h.label}`, foreignP })
  } catch (error) {
    if (jevAsk) return { verdict: 'ask', jev, why: 'Jev: clear leak' }
    return omitUndefined({ verdict: 'ask' as const, jev, why: `could not check: ${message(error)}` })
  }
}

type Ruled = { verdicts: { rule: KeyedRule; verdict: RuleVerdict; jev?: number; haiku?: RuleLabel }[]; couldNot: boolean }

/** The rule judge (D28): Haiku judges every rule, beside the leak call; Jev's one question per rule (same request as the leak questions) must agree with a `broken`. */
async function ruleJudge($: $, command: string, rules: readonly KeyedRule[], answers: unknown, files: readonly RuleFile[]): Promise<Ruled> {
  if (rules.length === 0) return { verdicts: [], couldNot: false }
  const jev = answers === undefined ? new Map<string, number>() : jevRuleProbabilities(answers, rules)
  let labels = new Map<string, RuleLabel>()
  let couldNot = false
  try {
    labels = await twice(() => askRulesHaiku($, command, rules, files))
  } catch (error) {
    logQuietly($, `rules check failed: ${message(error)}`)
    couldNot = true
  }
  return { verdicts: rules.map(rule => omitUndefined({ rule, verdict: ruleVerdict(jev.get(rule.key), labels.get(rule.key)), jev: jev.get(rule.key), haiku: labels.get(rule.key) })), couldNot }
}

/** A rule that stops a command; `unclear`: the judges could not tell (`ruleUnclear`), which changes the words, never the decision. */
export type AskRule = KeyedRule & { unclear?: true }

/** What a command's check came to. `asks` holds each rule that stops it, `ruleLog` the numbers behind the rules that refused or stopped it. A `couldNot` outcome is never cached. */
export type Checked = {
  action: 'run' | 'ask' | 'refuse'
  why?: string
  digest?: Digest
  leakAsk: boolean
  asks: AskRule[]
  ruleLog: RuleLog[]
  foreign?: number
  refusal?: Refusal
  couldNot?: 'leak' | 'rules' | 'both'
  /** The check was written to the log (a query that filled the cache leaves it for the real call). */
  logged?: boolean
  jev?: number
  haiku?: string
}

export async function judgeCommand($: $, command: string, secrets: readonly Secret[], names: readonly string[], files: readonly RuleFile[]): Promise<Checked> {
  const rules = rulesOf(secrets, names)
  const answers = await jevAnswers($, command, names, rules)
  const [leak, ruled] = await Promise.all([leakJudge($, command, names, answers), ruleJudge($, command, rules, answers, files)])
  const couldLeak = (leak.why ?? '').startsWith('could not check')
  const decision = decideRules(ruled.verdicts)
  // A rules check that failed leaves every rule unsure: that is not a finding, the reason says the check failed.
  const unclear = new Set(ruled.verdicts.filter(v => ruleUnclear(v.jev, v.haiku)).map(v => v.rule.key))
  const asks: AskRule[] = ruled.couldNot ? [] : decision.asks.map(r => (unclear.has(r.key) ? { ...r, unclear: true as const } : r))
  let couldNot: Checked['couldNot']
  if (couldLeak && ruled.couldNot) couldNot = 'both'
  else if (couldLeak) couldNot = 'leak'
  else if (ruled.couldNot) couldNot = 'rules'
  const leakAsk = leak.verdict === 'ask' && !couldLeak
  // The rules behind the decision, as ids and numbers only (a log entry holds no rule text and no command).
  const involved = new Set(asks.map(r => r.key))
  if (decision.refuse !== undefined) involved.add(decision.refuse.key)
  const ruleLog = ruled.verdicts.filter(v => involved.has(v.rule.key)).map(v => omitUndefined({ rule: `${v.rule.name}#${v.rule.id}`, jev: v.jev, haiku: v.haiku }))
  const shared = { ...omitUndefined({ why: leak.why, jev: leak.jev, haiku: leak.haiku, couldNot, foreign: leak.foreignP }), ruleLog, leakAsk, asks }
  if (decision.refuse !== undefined) return { ...shared, action: 'refuse', refusal: { kind: 'rule', rule: decision.refuse } }
  if (leak.foreignP !== undefined) return { ...shared, action: 'refuse', refusal: { kind: 'foreign', names: [...names] } }
  return { ...shared, action: couldNot !== undefined || leakAsk || asks.length > 0 ? 'ask' : 'run' }
}

/**
 * The files of one command. `files`: what the rules judge is shown. `key`: what a verdict and an allowance hold for, the shown texts and
 * a hash of each whole file, so an edit the judge would not be shown (past the cut, or with a locked secret) counts too.
 * `isComplete`: false when the command may run a script that was not read, so a change to it goes unnoticed. `unread`: those scripts.
 */
export type Sources = { files: RuleFile[]; key: string; isComplete: boolean; unread: Unread[] }

export const NO_FILES: Sources = { files: [], key: '', isComplete: true, unread: [] }

async function sha256(text: string): Promise<string> {
  return Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text))), b => b.toString(16).padStart(2, '0')).join('')
}

function sourcesOf(plan: FilePlan, texts: ReadonlyMap<string, string>, hashes: ReadonlyMap<string, string>): Sources {
  const files = assembleFiles(plan, texts)
  const key = [...files.map(f => `${f.path}\u0000${f.text}`), ...plan.map(e => hashes.get(e.path) ?? '')].join('\u0001')
  return { files, key, isComplete: plan.every(e => hashes.has(e.path)), unread: unreadOf(plan, texts) }
}

// Cache key of a verdict: the command and each named secret's fingerprint, so a rule changed in any session is never judged by an old verdict.
// The files the rules judge reads are part of the key too (as sent, so masked): an edited script is judged again.
export const cacheKey = (command: string, secrets: readonly Secret[], sources: Sources): string =>
  `${command}\u0000${secrets.map(s => `${s.name}=${fingerprint(s)}`).join('\u0000')}\u0001${sources.key}`

/**
 * The local scripts a command runs or reads, for the rules judge only (never Jev, the digest, a log, the store or a dialog).
 * Each file must resolve (links followed) to a regular file under 1 MB with a source extension, then its text is masked by the
 * helper (with the values of the command's own secrets), cut, and passed through `session.redact`. The whole step (file reads,
 * masking, redact) shares one 2 s deadline; whatever is not fully masked by then (a locked secret, a helper that fails) or
 * could not be read leaves that path listed as "not shown" so the judge knows it was left out.
 */
export async function ruleFiles($: $, command: string, names: readonly string[]): Promise<Sources> {
  let plan: FilePlan
  try {
    plan = planFiles(command, await $.session.cwd(), (await $.env.get('HOME')) ?? '')
  } catch (error) {
    logQuietly($, `rule files failed: ${message(error)}`)
    return sourcesOf([{ path: UNRESOLVED, use: 'unresolved' }], new Map(), new Map())
  }
  if (plan.length === 0) return NO_FILES
  const texts = new Map<string, string>()
  const hashes = new Map<string, string>()
  const work = async (): Promise<void> => {
    await Promise.all(
      plan
        .filter(e => e.use === 'read')
        .map(async ({ path }) => {
          try {
            const stat = await $.fs.stat(path, { resolve: true })
            // What the path leads to is what counts: a link named q.sql may lead to a key.
            if (stat.kind !== 'file' || stat.realPath === undefined || !isSourcePath(stat.realPath) || stat.size > FILE_BYTES_MAX) return
            const text = await $.fs.read(stat.realPath)
            if (typeof text !== 'string') return
            hashes.set(path, await sha256(text))
            // Masked whole before the cut, so a value that straddles the cut leaves no prefix. A secret that is locked cannot be masked: the file stays out.
            const masked = await maskTry($, names, text)
            if (masked !== undefined) texts.set(path, await $.session.redact(cutFile(masked)))
          } catch {
            // Missing, unreadable, refused, too big or not maskable: listed as not shown.
          }
        }),
    )
  }
  try {
    await withDeadline($, FILES_DEADLINE_MS, 'files', work())
  } catch (error) {
    logQuietly($, `rule files: ${message(error)}`)
  }
  // Copies: a read still running after the deadline must not change what is sent.
  return sourcesOf(plan, new Map(texts), new Map(hashes))
}

export const ruleLogOf = (c: Checked): RuleLog[] | undefined => (c.ruleLog.length > 0 ? c.ruleLog : undefined)

export const logWhy = (c: Checked): string | undefined => (c.asks.length > 0 ? `${c.why === undefined ? '' : `${c.why}; `}asks for a rule` : c.why)
