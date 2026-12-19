import type { EngineInterface, Register, ToolCallResult } from 'claude-code'

import { changeNote, type Delta } from './lib/changes.js'
import { parseCommand } from './lib/command.js'
import { type Config, DEFAULTS, resolveConfig } from './lib/config.js'
import { afterHaiku, afterJev } from './lib/decide.js'
import { checkDescription } from './lib/describe.js'
import { allowDialog, type Dialog, GRANT_REPO, grantDialog, KEEP_RULES, levelDialog, NO_RULES, removeDialog, requestDialog, revokeDialog, ruleAddDialog, ruleKindDialog, ruleRemoveDialog, updateDialog, type Who } from './lib/dialogs.js'
import { DIGEST_SYSTEM, digestBlock, digestLines, digestRow, type Digest, digestPrompt, parseDigest } from './lib/digest.js'
import { type Answer, HELPER, isTicket, KEYCHAIN_READ, listingOf, type Listing, mentionsHelper, parseAnswer, type Request, secretOf, statusOk, unwrapCommand, updateOf, usedAsVariable, wrapCommand } from './lib/helper.js'
import { HAIKU_SYSTEM_V2, haikuPrompt, JEV_QUESTIONS_V2, jevState, type Label, parseHaiku, parseJev } from './lib/judges.js'
import { listRows, listText } from './lib/list.js'
import { appendLog, type LogEntry, logLine, type RuleLog } from './lib/log.js'
import { findNames, mintName, NAME_PROBE } from './lib/names.js'
import { checkPrograms, describedBy, type Grant, grantReaches, isLevel, isUsable, isWeaker, type Level, LEVELS, type Rule, type Secret, stricter, usable, widensPrograms, type Workspace } from './lib/registry.js'
import {
  addRule,
  checkRule,
  checkSuggested,
  decideRules,
  fingerprint,
  FOREIGN_REFUSE_AT_LEAST,
  foreignRefusal,
  jevForeign,
  jevRuleProbabilities,
  jevRuleQuestions,
  type KeyedRule,
  LEVEL_WORDS,
  parseRules,
  type Refusal,
  refusalLabel,
  refusalReason,
  abbreviate,
  ruleLines,
  secretState,
  unseenNote,
  type RuleKind,
  type RuleLabel,
  ruleSentence,
  type Verdict as RuleVerdict,
  rulesFrom,
  rulesOf,
  RULES_SYSTEM,
  rulesPrompt,
  ruleUnclear,
  ruleVerdict,
  staleNote,
  type Suggested,
} from './lib/rules.js'
import { assembleFiles, cutFile, FILE_BYTES_MAX, type FilePlan, isSourcePath, planFiles, type RuleFile } from './lib/files.js'
import {
  askCauses,
  composeAskReason,
  autoModeReason,
  couldNotCheckReason,
  DENIED_TEXT,
  DISMISSED_TEXT,
  denyGrant,
  guardLine,
  HELP,
  HELPER_MENTION,
  HELPER_SECTION,
  HELPER_SETUP,
  helperRefusal,
  keychainReason,
  ONLY_PERSON_LEVEL,
  ONLY_PERSON_PROGRAMS,
  promptSection,
  secretLines,
  TOOLS,
  toolFull,
  unknownSecret,
  updateTip,
  usedLine,
  warningLines,
} from './lib/text.js'
import { drawBox, drawCard, drawList, drawTip } from './card.js'
import { boxQuestion, boxRows, type Card, type CardRow, cardFor, cleanCommand, cleanWords, commandView, deniedReason, fullQuestion, type Said, shortQuestion, WORDS_MAX } from './lib/card.js'

type $ = EngineInterface
type Outcome = 'stored' | 'cancelled' | 'timeout' | 'failed'
type Verdict = 'run' | 'ask'

const PLUGIN = 'secret-steward'
const LOG = 'log'
const ASK_NO = "Don't run it"
const ASK_YES = 'Run it once'
const JEV_DEADLINE_MS = 4000
const HAIKU_DEADLINE_MS = 20_000
const DIGEST_DEADLINE_MS = 6000
/** All the reads of the files a command runs, together. */
const FILES_DEADLINE_MS = 2000
const USED_ROW_EVERY_MS = 10_000
const CACHE_MAX = 200
/** A call to the helper that waits for nobody: status, list, warn, mask. */
const CALL_MS = 20_000
/** The question at session start, which must not hold the session up. */
const START_MS = 3_000
/** Remove, set_value, grant and every looser change open the helper's approval window at any level: they wait as long as a typed value does. */
const windowMs = (): number => config.promptTimeoutSec * 1000 + TYPING_MARGIN_MS
/** Added to the prompt timeout for a call that opens the helper's window: typing, or the approval that may come first. */
const TYPING_MARGIN_MS = 90_000
// A command names a secret (tool.call, tool.run), or touches the store, the helper or one of its names (tool.check).
const CHECK_PROBE = /claude-secret-input|secret-steward|\bsecurity\b|\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/

// The runtime matcher holds the command regex; its type is the plain Bash matcher, because narrowing every
// tool's input on a `command` key is a type instantiation too deep for tsc (TS2589).
const BASH_NAMED = { tool: 'Bash', command: NAME_PROBE } as unknown as { tool: 'Bash' }

/** What the plugin remembers of one command it wrapped: its ticket is how the helper and the later hooks find it again. */
type Ticketed = { ticket: string; command: string; wrapped: string; names: string[]; levels: Record<string, Level> }
const TICKETS_MAX = 500

// Module memory: lives for the session, never stored. The plugin holds no value, and no secret list either: the helper does (D63).
let config: Config = DEFAULTS
let isInteractive = true
/** The workspace of the session's project root, kept until the root changes. */
let workspace: { folder: string; found: Workspace } | undefined
let judged = new Map<string, Checked>()
// The answer of each real tool.check by its tool_use_id and command (bounded): a repeated check of one call changes nothing a
// second time, and a command rewritten under the same id is judged again.
let answers = new Map<string, Promise<CheckAnswer>>()
let pendingNames = new Set<string>()
// Invariant: one entry per injected secret name, the ms its used row last printed, pruned once older than
// USED_ROW_EVERY_MS and reset on reload. Module memory only (never the store). Each name has its own window.
let usedAt = new Map<string, number>()
// Refusals in a row (D29), reset by any check that is not refused. The last refused command is what `/secret allow` lets run once.
let refusals = 0
let lastRefused: { command: string; refusal: Refusal } | undefined
// Exact command text -> the time its one-time allowance ends.
let allowed = new Map<string, number>()
// What the model was last told about each secret: name -> fingerprint of its description, rules, level and programs (D27).
let told = new Map<string, string>()
let writes: Promise<unknown> = Promise.resolve()
// The id of the main loop's running turn (D31): a dismissed approval dialog ends it. Never a subagent's.
let mainTurn: string | undefined
// Approval dialogs open now, by their full question: the card is drawn only for one of these. `ids`: the open calls that asked it
// (two calls can ask the same text). `short` and `boxed` are the questions under the card and under the box.
let pending = new Map<string, { card: Card; short: string; boxed: string; ids: Set<string>; drawn: boolean }>()
// Invariant: one entry per call whose own dialog is open, deleted when it closes, however it closes. `rows` are drawn on that call's
// transcript row; `surfaces` are the ones that drew them, so the dialog on a surface that drew no box keeps its card.
let boxes = new Map<string, { rows: CardRow[]; surfaces: Set<string>; drawn: () => void }>()
// The calls whose box stays while the helper waits for a touch (`always`): deleted when the call has run, or when the next main turn starts.
let waitBoxes = new Set<string>()
// Ticket -> the command it was made for (bounded). A command is wrapped only by this plugin, so a ticket not here is not ours.
let tickets = new Map<string, Ticketed>()
// The model's commands this plugin is asking Claude Code's own rules about right now: its own hook passes those through (no recursion).
let probing = new Map<string, number>()
// A downloaded version that waits for setup, as the helper last told; the one this session was shown; and the last answer of
// `/secret`, under which it is drawn.
let update: string | undefined
let updateShown: string | undefined
let lastAnswer: string | undefined
// Whether `status` showed a signed helper of protocol 1; reset when the helper stops answering.
let helperVerified = false
// Names the helper listed earlier in this session: with the helper down, these are still known secrets.
let seen = new Set<string>()

// `{ a: undefined }` is not `{}` in a stored row or a deep-equal check: drop the keys that hold nothing.
const omitUndefined = <T extends object>(fields: T): T => Object.fromEntries(Object.entries(fields).filter(([, v]) => v !== undefined)) as T

const message = (error: unknown): string => (error instanceof Error ? error.message : String(error))

// Error text only ever comes from our own calls; a value is never part of one: the plugin holds none.
function logQuietly($: $, line: string): void {
  try {
    $.ui.log(line)
  } catch {
    // Nothing left to tell.
  }
}

function inOrder<T>(work: () => Promise<T>): Promise<T> {
  const run = writes.then(work, work)
  writes = run.catch(() => undefined)
  return run
}

// The store keeps only the decision log (D63).
async function readLog($: $): Promise<LogEntry[]> {
  const value = await $.store.get(LOG)
  return Array.isArray(value) ? (value as LogEntry[]) : []
}

function record($: $, entry: Omit<LogEntry, 'at'>): Promise<void> {
  return inOrder(async () => {
    try {
      const at = new Date(await $.clock.now()).toISOString()
      await $.store.set(LOG, appendLog(await readLog($), { at, ...entry }))
    } catch (error) {
      logQuietly($, `log write failed: ${message(error)}`)
    }
  })
}

async function withDeadline<T>($: $, ms: number, label: string, work: Promise<T>): Promise<T> {
  return Promise.race([
    work,
    $.clock.sleep(ms).then((): never => {
      throw new Error(`${label} timed out`)
    }),
  ])
}

async function currentWorkspace($: $): Promise<Workspace> {
  // Read each time: `/cd` or a move to a worktree changes the root in the middle of a session. A `cd` in a command does not.
  const folder = await $.session.root()
  if (workspace?.folder === folder) return workspace.found
  const at = await $.vcs.detect({ path: folder }).catch(() => null)
  const found = at === null ? { root: folder, mainRoot: null } : { root: at.root, mainRoot: at.mainRoot }
  workspace = { folder, found }
  return found
}

async function apiKey($: $): Promise<string | undefined> {
  if (config.apiKey) return config.apiKey
  const fromEnv = await $.env.get('TYPESAFE_API_KEY')
  if (fromEnv) return fromEnv
  const env = (await $.settings.read())['env']
  if (env && typeof env === 'object') {
    const value = (env as Record<string, unknown>)['TYPESAFE_API_KEY']
    if (typeof value === 'string' && value) return value
  }
  return undefined
}

// A registered tool's result is validated as a string.
const answer = (text: string) => ({ result: text, content: [{ type: 'text' as const, text }] })

// ---- the helper (D56, D63) ----

/** One request to the helper, over `secret-steward call` (docs/protocol.md). Never throws: a helper that is missing or silent is an `unavailable` answer with `dead` set. */
async function call($: $, request: Request, timeoutMs: number = CALL_MS): Promise<Answer> {
  try {
    const r = await $.process.run([HELPER, 'call'], { stdin: JSON.stringify(request), timeoutMs })
    return parseAnswer(r.stdout)
  } catch {
    // The error text could carry the request; none of it is kept.
    return { ok: false, error: 'unavailable', message: 'The helper could not be started.', dead: true }
  }
}

/** True when the helper is missing, silent or not the signed program: the person must run `secret-steward setup`. */
const isDown = (a: Answer): boolean => !a.ok && (a.dead === true || a.error === 'unsigned')

/** What the model and the person are told about a refused call: the helper's own sentence, or the setup sentence when it is down. */
const failureText = (a: Answer): string => (a.ok ? '' : isDown(a) ? HELPER_SETUP : a.message)

type Live = ({ ok: true } & Listing) | { ok: false; text: string }

/** Asks the helper who it is. False: it cannot be used. */
async function verifyHelper($: $, timeoutMs: number = CALL_MS): Promise<boolean> {
  const status = await call($, { op: 'status' }, timeoutMs)
  if (!status.ok || !statusOk(status)) return false
  update = updateOf(status)
  helperVerified = true
  return true
}

/** One line in the chat, for the person alone, once per session and version. */
function tellUpdate($: $): void {
  if (!isInteractive || update === undefined || update === updateShown) return
  updateShown = update
  $.ui.log(updateTip(update))
}

/** The secrets and grants as the helper has them now, after checking that it is signed and speaks protocol 1 (once; again after a failure). */
async function listing($: $): Promise<Live> {
  if (!helperVerified && !(await verifyHelper($))) return { ok: false, text: HELPER_SETUP }
  const a = await call($, { op: 'list' })
  if (!a.ok) {
    if (isDown(a)) helperVerified = false
    return { ok: false, text: HELPER_SETUP }
  }
  update = updateOf(a)
  const l = listingOf(a)
  for (const s of l.secrets) seen.add(s.name)
  return { ok: true, ...l }
}

/** The text of the helper's own text of a masked `text`: the helper replaces each value with `[secret:NAME]`. `undefined` when a named secret is locked (it could not be masked). Throws when the helper cannot answer. */
async function maskTry($: $, names: readonly string[], text: string): Promise<string | undefined> {
  if (text === '' || names.length === 0) return text
  const a = await call($, { op: 'mask', names: [...names], text })
  if (!a.ok) throw new Error('the helper could not mask the text')
  return a['complete'] === true && typeof a['text'] === 'string' ? a['text'] : undefined
}

const randomTicket = (): string => Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')

/** True when the helper listed this name earlier, or the command uses it as $NAME: with the helper down those are the commands to refuse. */
const surelySecret = (command: string, name: string): boolean => seen.has(name) || usedAsVariable(command, name)

/** True when `true`: some named secret is `always`. */
const strictest = (secrets: readonly Secret[], extra: readonly Level[] = []): Level => [...secrets.map(s => s.level), ...extra].reduce<Level>((a, b) => stricter(a, b), 'open')

/** True when the note went into the session; a caller that must not repeat a note marks it told only then. */
async function reminder($: $, text: string): Promise<boolean> {
  try {
    const r = await $.session.append({ message: { type: 'user', content: [{ type: 'text', text: `secret-steward: ${text}` }] } })
    // A hook above can refuse the row: the call then resolves to { deny } and nothing was stored.
    if (r.deny !== undefined) {
      logQuietly($, `reminder refused: ${r.deny.slice(0, 100)}`)
      return false
    }
    return true
  } catch (error) {
    logQuietly($, `reminder failed: ${message(error)}`)
    return false
  }
}

/** The model has been told these secrets as they are now (a tool answer, a note, the prompt section). */
function markTold(secrets: readonly Secret[]): void {
  for (const s of secrets) told.set(s.name, fingerprint(s))
}

/** After a delta note: the model now has the full state only if it had the state from just before the change. Otherwise `told` stays, and the stale note follows. */
async function markAfterDelta($: $, name: string, before: string | undefined): Promise<void> {
  if (before === undefined || told.get(name) === before) await markNamed($, name)
}

async function markNamed($: $, ...names: string[]): Promise<void> {
  const l = await listing($)
  if (l.ok) markTold(l.secrets.filter(s => names.includes(s.name)))
}

/** Appends one note per secret whose description, rules, level or programs differ from what the session was told (D27). `unseen`: a name never told counts too (after a plugin reload). */
async function staleNotes($: $, candidates: readonly { name: string }[], unseen: boolean): Promise<void> {
  try {
    const l = await listing($)
    if (!l.ok) return
    for (const c of candidates) {
      const s = l.secrets.find(x => x.name === c.name)
      if (s === undefined) continue
      const was = told.get(s.name)
      if (was === fingerprint(s) || (was === undefined && !unseen)) continue
      // Marked only once the note is in: a failed append is tried again next time.
      if (await reminder($, was === undefined ? unseenNote(s) : staleNote(s))) told.set(s.name, fingerprint(s))
    }
  } catch (error) {
    logQuietly($, `stale note failed: ${message(error)}`)
  }
}

// ---- grants (D6) ----

type Asked = { answer: 'approved'; choice: string } | { answer: 'denied' | 'dismissed' }

/** Shows a confirmation dialog. The safe option is first, so only a later option approves; a dismissed dialog is a refusal (D24). */
async function confirm($: $, dialog: Dialog): Promise<Asked> {
  let choice: string
  try {
    choice = await $.ui.ask(dialog.question, { options: dialog.options, header: 'Secret' })
  } catch {
    return { answer: 'dismissed' }
  }
  return dialog.options.slice(1).includes(choice) ? { answer: 'approved', choice } : { answer: 'denied' }
}

type Granted = { answer: 'approved'; scope: 'path' | 'repo' } | { answer: 'denied' | 'dismissed' | 'gone' } | { answer: 'failed'; text: string }

/** The grant dialog (D6): asks, and has the helper store the grant when approved. `only` is the scope the person chose in `/secret grant`. */
async function askGrant($: $, s: Secret, who: Who, only?: 'path' | 'repo'): Promise<Granted> {
  const ws = await currentWorkspace($)
  const asked = await confirm($, grantDialog({ name: s.name, description: s.description, home: s.home, root: ws.root, hasMain: ws.mainRoot !== null, who, by: describedBy(s), only }))
  if (asked.answer !== 'approved') {
    await record($, { kind: 'grant', names: [s.name], outcome: asked.answer, why: who })
    return { answer: asked.answer }
  }
  const scope = asked.choice === GRANT_REPO && ws.mainRoot !== null ? 'repo' : 'path'
  const key = scope === 'repo' ? (ws.mainRoot as string) : ws.root
  // A protected secret may ask for a touch before the helper stores the grant.
  // The helper refuses a grant that Claude asked for: the person's approval in the dialog above is the decision, so it is theirs.
  const a = await call($, { op: 'grant', name: s.name, by: 'person', key, kind: scope }, windowMs())
  if (!a.ok) {
    // The secret may have been removed while the dialog was open: no grant row for a name that is gone.
    if (a.error === 'unknown_secret') return { answer: 'gone' }
    await record($, { kind: 'grant', names: [s.name], outcome: a.error === 'declined' ? 'denied' : 'failed', why: who })
    return a.error === 'declined' ? { answer: 'denied' } : { answer: 'failed', text: failureText(a) }
  }
  await record($, { kind: 'grant', names: [s.name], outcome: scope, why: who })
  return { answer: 'approved', scope }
}

/** Asks for each secret not usable here. Returns a refusal text, or undefined when all may run. */
async function ensureGrants($: $, wanted: readonly Secret[], grants: readonly Grant[]): Promise<string | undefined> {
  const ws = await currentWorkspace($)
  for (const s of wanted) {
    if (isUsable(s, grants, ws)) continue
    const r = await askGrant($, s, 'agent')
    if (r.answer === 'failed') return r.text
    if (r.answer !== 'approved') return denyGrant(s.name)
    // The model never sees the dialog: this note is how it learns the grant.
    // One note: the grant, then the secret's description and rules (the model knows the secret only by name until now).
    if (await reminder($, `${changeNote({ kind: 'granted', name: s.name })} ${secretState(s)}`)) markTold([s])
  }
  return undefined
}
// ---- judging (D8, D11, D17, D28) ----

/** One Jev request: the leak questions and, when the command's secrets have rules, one question per rule. Returns the raw answers once the leak questions parse. */
async function askJev($: $, command: string, names: readonly string[], key: string, rules: readonly KeyedRule[]): Promise<unknown> {
  const state = jevState(await $.session.redact(command), names)
  const response = await withDeadline(
    $,
    JEV_DEADLINE_MS,
    'Jev',
    $.http.fetch(config.baseUrl, {
      method: 'POST',
      headers: { authorization: `Bearer ${key}`, 'content-type': 'application/json' },
      body: JSON.stringify({ model: config.jevModel, state, questions: { ...JEV_QUESTIONS_V2, ...jevRuleQuestions(rules) } }),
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
    model: config.judgeModel,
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
    model: config.judgeModel,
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
async function askDigest($: $, command: string, names: readonly string[]): Promise<Digest | undefined> {
  try {
    return await withDeadline($, DIGEST_DEADLINE_MS + 1000, 'digest', digestFor($, command, names))
  } catch (error) {
    logQuietly($, `digest failed: ${message(error)}`)
    return undefined
  }
}

/** Model text, masked before anyone sees it: `session.redact`, then the helper's `mask`. A locked secret cannot be masked; the redacted text alone stands (the model that wrote it never saw a value). Throws when the helper cannot answer. */
async function maskedModelText($: $, names: readonly string[], text: string): Promise<string> {
  const redacted = await $.session.redact(text)
  return (await maskTry($, names, redacted)) ?? redacted
}

async function digestFor($: $, command: string, names: readonly string[]): Promise<Digest | undefined> {
  const r = await $.model.complete({
    model: config.judgeModel,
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
  return parseDigest(await maskedModelText($, names, digestLines(first)))
}

// The row outlives the dialog, so the transcript shows what the person was told.
function logDigest($: $, names: readonly string[], digest: Digest): void {
  try {
    $.ui.log(`${names.join(', ')}: ${digestRow(digest)}`)
  } catch (error) {
    logQuietly($, `digest row failed: ${message(error)}`)
  }
}

async function twice<T>(work: () => Promise<T>): Promise<T> {
  try {
    return await work()
  } catch {
    return work()
  }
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
type AskRule = KeyedRule & { unclear?: true }

/** What a command's check came to. `asks` holds each rule that stops it, `ruleLog` the numbers behind the rules that refused or stopped it. A `couldNot` outcome is never cached. */
type Checked = {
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

async function judgeCommand($: $, command: string, secrets: readonly Secret[], names: readonly string[], files: readonly RuleFile[]): Promise<Checked> {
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


// Cache key of a verdict: the command and each named secret's fingerprint, so a rule changed in any session is never judged by an old verdict.
// The files the rules judge reads are part of the key too (as sent, so masked): an edited script is judged again.
const cacheKey = (command: string, secrets: readonly Secret[], files: readonly RuleFile[]): string =>
  `${command}\u0000${secrets.map(s => `${s.name}=${fingerprint(s)}`).join('\u0000')}\u0001${files.map(f => `${f.path}\u0000${f.text}`).join('\u0001')}`

/**
 * The local scripts a command runs or reads, for the rules judge only (never Jev, the digest, a log, the store or a dialog).
 * Each file must resolve (links followed) to a regular file under 1 MB with a source extension, then its text is masked by the
 * helper (with the values of the command's own secrets), cut, and passed through `session.redact`. The whole step (file reads,
 * masking, redact) shares one 2 s deadline; whatever is not fully masked by then (a locked secret, a helper that fails) or
 * could not be read leaves that path listed as "not shown" so the judge knows it was left out.
 */
async function ruleFiles($: $, command: string, names: readonly string[]): Promise<RuleFile[]> {
  let plan: FilePlan
  try {
    plan = planFiles(command, await $.session.cwd(), (await $.env.get('HOME')) ?? '')
  } catch (error) {
    logQuietly($, `rule files failed: ${message(error)}`)
    return []
  }
  if (plan.length === 0) return []
  const texts = new Map<string, string>()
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
  // A copy: a read still running after the deadline must not change what is sent.
  return assembleFiles(plan, new Map(texts))
}

const ALLOW_MS = 10 * 60_000

/** True once, when the person allowed exactly this command (`/secret allow`) and the ten minutes have not passed. */
async function consumeAllowance($: $, command: string): Promise<boolean> {
  const until = allowed.get(command)
  if (until === undefined) return false
  allowed.delete(command)
  return until > (await $.clock.now())
}

async function refuse($: $, command: string, names: readonly string[], c: Checked, live: boolean, secrets: readonly Secret[]): Promise<CheckAnswer> {
  const r = c.refusal as Refusal
  // A check that is not a real call (no tool_use_id) answers the same but leaves no trace: no count, no last refused, no row.
  if (live) {
    refusals += 1
    lastRefused = { command, refusal: r }
    await record($, omitUndefined({ kind: 'check' as const, names: [...names], outcome: 'refuse', why: refusalLabel(r), jev: c.jev, haiku: c.haiku, rules: ruleLogOf(c), foreign: c.foreign }))
    logQuietly($, r.kind === 'rule' ? `refused: breaks rule ${r.rule.id} of ${r.rule.name}` : `refused: sends ${names.join(', ')} to an unrelated host`)
  }
  // No dialog: a refused command is never approvable by a prompt (D29).
  return { decision: 'deny' as const, reason: refusalReason(r, Math.max(1, refusals), isInteractive, secrets) }
}

/** What the own approval dialog (D31) needs about an `ask`: the causes behind its reason, and the command as the engine will run it. */
type AskCase = {
  names: string[]
  command: string
  secrets: Secret[]
  leak?: { why?: string }
  rules: AskRule[]
  keychain: boolean
  couldNot?: 'leak' | 'rules' | 'both'
  digest?: Digest
}
type CheckAnswer = { decision: 'ask' | 'deny'; reason: string; ask?: AskCase } | undefined

/**
 * `live`: the check of a real call (it has a tool_use_id). A query or an unidentified check judges and answers but changes nothing.
 * `command` is the model's own command, never our wrapper. `wrapped`: the call's ticket, when the plugin wrapped it.
 */
async function checkBash($: $, command: string, live: boolean, wrapped: Ticketed | undefined): Promise<CheckAnswer> {
  const l = await listing($)
  if (!l.ok) {
    // A wrapped command was checked while the helper could still answer; one that cannot be checked now goes to the person.
    return wrapped === undefined ? undefined : { decision: 'ask', reason: couldNotCheckReason(wrapped.names) }
  }
  const present = findNames(command).filter(n => l.secrets.some(s => s.name === n))
  const isRead = KEYCHAIN_READ.test(command)
  const names = present
  const secrets = names.map(n => l.secrets.find(s => s.name === n) as Secret)
  // The Keychain read of a command, written to the log once per real call.
  const logKeychain = async () => {
    if (!live) return
    refusals = 0
    await record($, { kind: 'check', names: present, outcome: 'ask', why: 'reads the secret store' })
  }
  const keychainAsk = async (): Promise<CheckAnswer> => {
    await logKeychain()
    return { decision: 'ask', reason: keychainReason(), ask: { names: present, command, secrets, rules: [], keychain: true } }
  }
  // A Keychain-read token in a comment must not turn a refusal into a dialog: with rules in play, judge first (D29).
  if (isRead && rulesOf(secrets, names).length === 0) return keychainAsk()
  if (names.length === 0) return undefined
  if (live && (await consumeAllowance($, command))) {
    refusals = 0
    await record($, { kind: 'check', names, outcome: 'allowed', why: 'allowed once by the person' })
    return isRead ? keychainAsk() : undefined
  }
  // Only a command with rules to check has its files read.
  const files = rulesOf(secrets, names).length > 0 ? await ruleFiles($, command, names) : []
  const key = cacheKey(command, secrets, files)
  let checked = judged.get(key)
  if (checked === undefined) {
    checked = await judgeCommand($, command, secrets, names, files)
    // A refusal gets no digest and no dialog. A failed check is not remembered: the next call tries again.
    if (checked.action === 'ask' && checked.couldNot === undefined) checked.digest = await askDigest($, command, names)
    remember(key, checked)
  }
  if (checked.action === 'refuse') return refuse($, command, names, checked, live, secrets)
  if (live) refusals = 0
  // Once per cached verdict: a query that filled the cache leaves the entry for the real call.
  if (live && !checked.logged && !(isRead && checked.action === 'run')) {
    checked.logged = true
    await record($, omitUndefined({ kind: 'check' as const, names, outcome: checked.action, jev: checked.jev, haiku: checked.haiku, why: logWhy(checked), rules: ruleLogOf(checked), digest: checked.action === 'ask' && checked.couldNot === undefined ? checked.digest !== undefined : undefined }))
  }
  if (checked.action === 'run' && !isRead) return undefined
  if (isRead) await logKeychain()
  const ask = omitUndefined({ names, command, secrets, leak: checked.leakAsk ? { why: checked.why } : undefined, rules: checked.asks, keychain: isRead, couldNot: checked.couldNot, digest: checked.digest })
  return { decision: 'ask', reason: composeAskReason({ ...ask, digest: checked.digest && digestBlock(checked.digest) }), ask }
}

// ---- the own approval dialog (D31) ----

/** The person's typed words, masked for the model: redacted, then masked by the helper; a locked secret leaves the redacted text alone (they are the person's own words). */
async function typedWords($: $, names: readonly string[], typed: string): Promise<Said | undefined> {
  try {
    // The raw text is masked first: collapsing white space or dropping a zero-width character could break a value's match, or make one.
    const flat = cleanWords(await maskedModelText($, names, typed))
    if (flat === '') return undefined
    return { words: (await maskedModelText($, names, flat)).slice(0, WORDS_MAX) }
  } catch {
    return 'lost'
  }
}

/** One decision of the dialog, written once. `why` says the person typed an answer; the words are never logged. */
const recordAnswer = ($: $, names: readonly string[], outcome: 'approved' | 'denied' | 'dismissed', typed: boolean) =>
  record($, omitUndefined({ kind: 'check' as const, names: [...names], outcome, why: typed ? 'with a message' : undefined }))

/** What the box and the card draw for an ask: the case with the secret behind each rule's author. */
function viewOf(c: AskCase, hidden?: number) {
  return { ...c, rules: c.rules.map(r => ({ ...r, by: rulesFrom(c.secrets.find(s => s.name === r.name)).find(x => x.id === r.id)?.by })), ...(hidden === undefined ? {} : { hidden }) }
}

/**
 * Asks the person in the plugin's own dialog. Approval answers undefined (the engine's answer stands); a refusal tells the agent
 * what stopped it and to carry on; a dismissed dialog also ends the main turn. Throws only before the dialog opens, so the caller falls back to the native ask.
 */
async function askPerson($: $, c: AskCase, reason: string, agentId: string | undefined, id: string): Promise<CheckAnswer> {
  // The helper masks the command with the values it can read; a locked secret cannot be masked, and the command stays as Claude wrote it
  // (the transcript already holds it). Not `session.redact`: it also hides `Bearer $NAME`, and the person must see what they approve.
  // Cleaned first: a control character could split a value.
  const clean = cleanCommand(c.command)
  const { shown, hidden } = commandView((await maskTry($, c.names, clean)) ?? clean)
  const view = viewOf(c, hidden)
  const card = cardFor(view)
  // Built before anything is registered: a throw here leaves no entry behind.
  const rows = agentId === undefined ? boxRows(view) : undefined
  const full = fullQuestion(reason, shown)
  const entry = pending.get(full) ?? { card, short: shortQuestion(shown, card.rest), boxed: boxQuestion(shown), ids: new Set<string>(), drawn: false }
  entry.ids.add(id)
  pending.set(full, entry)
  // A subagent's call gets no box and no wait: the person may not have its row on screen, so its dialog keeps the card.
  let boxDrawn: Promise<void> | undefined
  if (rows !== undefined) {
    let drawn!: () => void
    boxDrawn = new Promise<void>(r => (drawn = r))
    boxes.set(id, { rows, surfaces: new Set(), drawn })
    redraw($)
  }
  // Idempotent: the catch closes before its own awaits, so the box goes at once; `finally` closes every other path.
  const close = () => {
    entry.ids.delete(id)
    if (entry.ids.size === 0 && pending.get(full) === entry) pending.delete(full)
    if (boxes.delete(id)) redraw($)
  }
  let choice: string
  try {
    if (boxDrawn !== undefined) await boxFirst($, boxDrawn)
    choice = await $.ui.ask(full, { options: [ASK_NO, ASK_YES], header: 'Secret' })
  } catch {
    close()
    // A rejection before the dialog was drawn is no dismissal: it never opened (another hook refused it, an engine error). The person is asked natively.
    if (!entry.drawn) {
      try {
        $.ui.log('the approval dialog could not open; the native ask is used', { to: 'debug' })
      } catch {
        // Nothing left to tell.
      }
      throw new Error('the approval dialog could not open')
    }
    await recordAnswer($, c.names, 'dismissed', false)
    if (agentId === undefined && mainTurn !== undefined) {
      try {
        await $.turn.abort({ turnId: mainTurn })
      } catch (error) {
        logQuietly($, `abort failed: ${message(error)}`)
      }
    }
    return { decision: 'deny', reason: DISMISSED_TEXT }
  } finally {
    close()
  }
  if (choice === ASK_YES) {
    await recordAnswer($, c.names, 'approved', false)
    return undefined
  }
  const said = choice === ASK_NO ? undefined : await typedWords($, c.names, choice)
  await recordAnswer($, c.names, 'denied', said !== undefined)
  return { decision: 'deny', reason: deniedReason({ causes: askCauses(c), ...(said === undefined ? {} : { said }), secrets: c.secrets }) }
}

/**
 * A dialog that opens before the row has its box draws the short card first and then shrinks; in a real terminal that leaves blank rows
 * and pushes the box out of a small window. So the dialog waits for the box, at most BOX_WAIT_MS: past that, or when the clock fails,
 * it opens anyway and keeps the card. Never throws.
 */
const BOX_WAIT_MS = 300
async function boxFirst($: $, drawn: Promise<void>): Promise<void> {
  try {
    await Promise.race([drawn, $.clock.sleep(BOX_WAIT_MS)])
  } catch {
    // The dialog opens with the card.
  }
}

type CheckEvent = { approver?: string; agentId?: string; tool_use_id?: string }

/** Asks the engine to draw its `ui.render` components again; a failure here never changes an answer. */
function redraw($: $): void {
  try {
    $.ui.invalidate('ui.render')
  } catch (error) {
    logQuietly($, `redraw failed: ${message(error)}`)
  }
}

/**
 * The own dialog replaces the native ask only where a person answers and the engine itself would not ask (approving ours must not skip its question).
 * The summary row of a real call comes once: after the answer when the own dialog was used (its box or card already says it), else before the native ask.
 */
async function settle($: $, e: CheckEvent, engine: string, answer: CheckAnswer, live: boolean): Promise<CheckAnswer> {
  if (answer === undefined || answer.ask === undefined) return answer
  const { ask, ...native } = answer
  const summary = () => {
    if (live && ask.digest !== undefined) logDigest($, ask.names, ask.digest)
  }
  const id = e.tool_use_id
  try {
    if (!live || id === undefined || !isInteractive || e.approver !== 'person' || engine !== 'allow') return native
    return await askPerson($, ask, answer.reason, e.agentId, id)
  } catch (error) {
    logQuietly($, `approval dialog failed: ${message(error)}`)
    return native
  } finally {
    summary()
  }
}

const ruleLogOf = (c: Checked): RuleLog[] | undefined => (c.ruleLog.length > 0 ? c.ruleLog : undefined)

const logWhy = (c: Checked): string | undefined => (c.asks.length > 0 ? `${c.why === undefined ? '' : `${c.why}; `}asks for a rule` : c.why)

function remember(key: string, checked: Checked): void {
  if (checked.couldNot !== undefined) return
  if (judged.size >= CACHE_MAX) judged.delete(judged.keys().next().value as string)
  judged.set(key, checked)
}

/** Tells the helper the checks of this run are done, with what they found (an empty list when nothing). A failure is not fatal: the helper's window then says the checks did not run. */
async function warn($: $, ticket: string, warnings: string[]): Promise<void> {
  const a = await call($, { op: 'warn', ticket, warnings })
  if (!a.ok) logQuietly($, `warn failed: ${a.message}`)
}

/** Draws the red rows on the call's own row while the helper waits for a touch (`always`): the dialog is not used for these. */
function showWhileWaiting($: $, e: CheckEvent, ask: AskCase): void {
  const id = e.tool_use_id
  if (id === undefined || id === '' || e.agentId !== undefined) return
  boxes.set(id, { rows: boxRows(viewOf(ask)), surfaces: new Set(), drawn: () => undefined })
  waitBoxes.add(id)
  redraw($)
}

function stopWaiting($: $, id: string | undefined): void {
  if (id === undefined || !waitBoxes.delete(id)) return
  boxes.delete(id)
  redraw($)
}

// ---- the check of a command (D56) ----

/** The verdict the engine gave, or the one the engine's own rules gave for the model's command when they are the stricter. */
type Verdict3 = { decision: 'allow' | 'ask' | 'deny'; reason?: string }

const PROBE_FAILED = 'secret-steward: could not ask Claude Code whether its own rules allow the command this call runs; approve only if it should run.'

/** The verdict of the engine's own rules (permission rules, modes, other hooks) for the model's own command: the wrapper hides it from them. A failed probe is an ask. */
async function probeOriginal($: $, original: string): Promise<Verdict3> {
  probing.set(original, (probing.get(original) ?? 0) + 1)
  try {
    const r = await $.tool.check({ tool: 'Bash', input: { command: original } })
    return { decision: r.decision, ...(r.reason === undefined ? {} : { reason: r.reason }) }
  } catch {
    return { decision: 'ask', reason: PROBE_FAILED }
  } finally {
    const left = (probing.get(original) ?? 1) - 1
    if (left <= 0) probing.delete(original)
    else probing.set(original, left)
  }
}

/**
 * The answer of `tool.check` for one Bash call, or undefined when the engine's answer stands. It never answers `allow`.
 * A command the plugin wrapped is checked as the model wrote it: first by the engine's own rules, then by the judges.
 */
async function checkCommand($: $, e: CheckEvent, engine: Verdict3, command: string, live: boolean): Promise<{ decision: 'ask' | 'deny'; reason: string } | undefined> {
  const run = unwrapCommand(command)
  let original = command
  let wrapped: Ticketed | undefined
  if (run !== undefined) {
    wrapped = tickets.get(run.ticket)
    // A wrapper with a ticket the plugin did not make, or one that was changed after it was made, is somebody else's call of the helper.
    if (wrapped === undefined || wrapped.wrapped !== command) return { decision: 'deny', reason: HELPER_MENTION }
    original = wrapped.command
  }
  if (mentionsHelper(original)) return { decision: 'deny', reason: HELPER_MENTION }
  let verdict = engine
  if (wrapped !== undefined) {
    const probe = await probeOriginal($, original)
    if (probe.decision === 'deny') return { decision: 'deny', reason: probe.reason ?? 'denied by Claude Code\'s own rules' }
    if (probe.decision === 'ask' && verdict.decision !== 'ask') verdict = probe
  }
  // What stands when the judges find nothing: the engine's answer, or the engine's rules for the model's command when those ask.
  const standing = verdict === engine ? undefined : { decision: 'ask' as const, reason: verdict.reason ?? PROBE_FAILED }
  const a = await checkBash($, original, live, wrapped)
  if (a?.decision === 'deny') return { decision: 'deny', reason: a.reason }
  // A query (no tool_use_id) is not a run: it tells the helper nothing.
  const ticket = live ? wrapped?.ticket : undefined
  if (a === undefined) {
    if (ticket !== undefined) await warn($, ticket, [])
    return standing
  }
  const ask = a.ask
  const level = wrapped === undefined || ask === undefined ? undefined : strictest(ask.secrets, Object.values(wrapped.levels))
  if (ask !== undefined && ticket !== undefined && level === 'always') {
    // An `always` secret asks for a touch on every run: what the judges found goes to the helper's window, never to a second dialog.
    const findings = { ...ask, keychain: false }
    await warn($, ticket, warningLines(findings))
    // The reading of the secret store by hand is not a judge's finding: it still goes to the person.
    if (ask.keychain) return { decision: 'ask', reason: keychainReason() }
    showWhileWaiting($, e, findings)
    return standing
  }
  const settled = await settle($, e, verdict.decision, a, live)
  if (ticket !== undefined && settled?.decision !== 'deny') await warn($, ticket, settled === undefined ? [] : warningLines(ask ?? { names: [], rules: [] }))
  if (settled === undefined) return standing
  return { decision: settled.decision, reason: settled.reason }
}

// ---- injection ----

type BashCall = { command: string } & Record<string, unknown>

/** The tool.call body, typed loosely: the engine's Bash call type is too deep for tsc to narrow here (TS2589). */
async function injectBash($: $, e: BashCall, next: (e: BashCall) => Promise<ToolCallResult>): Promise<ToolCallResult> {
  const l = await listing($)
  if (!l.ok) {
    // Which names are secrets is unknown now: refuse only what surely is one.
    const sure = findNames(e.command).filter(n => surelySecret(e.command, n))
    return sure.length === 0 ? next(e) : { deny: helperRefusal(sure) }
  }
  const named = findNames(e.command).flatMap(n => l.secrets.filter(s => s.name === n))
  if (named.length === 0) return next(e)
  const refused = await ensureGrants($, named, l.grants)
  if (refused !== undefined) return { deny: refused }
  await staleNotes($, named, true)
  const ws = await currentWorkspace($)
  const names = named.map(s => s.name)
  const ticket = randomTicket()
  // No --main: the helper finds the main worktree itself, and a wrong one is refused.
  const wrapped = wrapCommand({ ticket, names, root: ws.root, main: null, command: e.command })
  if (tickets.size >= TICKETS_MAX) tickets.delete(tickets.keys().next().value as string)
  tickets.set(ticket, { ticket, command: e.command, wrapped, names, levels: Object.fromEntries(named.map(s => [s.name, s.level])) })
  // `run_in_background` stays as the model set it: the helper masks the stream itself.
  return next({ ...e, command: wrapped })
}

/** The names a wrapped command runs with, from the ticket the plugin made; none for any other command. */
function wrappedNames(command: string): string[] {
  const run = unwrapCommand(command)
  const made = run === undefined ? undefined : tickets.get(run.ticket)
  return made !== undefined && made.wrapped === command ? made.names : []
}

// ---- changing secrets ----

const outcomeOf = (a: Answer): Outcome => (a.ok ? 'stored' : a.error === 'declined' ? 'cancelled' : a.error === 'timeout' ? 'timeout' : 'failed')

const outcomeText = (o: Outcome, name: string, retry: string, done: 'stored' | 'changed' = 'stored', why = ''): string => {
  switch (o) {
    case 'stored':
      return `Stored. Use it in Bash as $${name}. You cannot read the value.`
    case 'cancelled':
      return `The person cancelled; nothing was ${done}. Do not ask again unless they say so.`
    case 'timeout':
      return `The person did not answer in time; nothing was ${done}.`
    case 'failed':
      return `${why === '' ? 'The helper could not ask the person.' : why} Nothing was ${done}.${retry === '' ? '' : ` Ask the person to run: ${retry}`}`
  }
}

type Added = { text: string; stored: boolean; name?: string; level?: Level }

/** A new secret: the description, programs and rules are checked here, the person approves (Claude's request) and chooses the level, and the helper takes the value in its own window (D4, D20, D35). */
async function addSecret($: $, requested: string, description: unknown, by: Who, extra: { suggested?: readonly Suggested[]; programs?: unknown; level?: unknown } = {}): Promise<Added> {
  const described = checkDescription(description)
  if ('error' in described) return { text: described.error, stored: false }
  const programs = checkPrograms(extra.programs)
  if ('error' in programs) return { text: programs.error, stored: false }
  if (extra.level !== undefined && !isLevel(extra.level)) return { text: 'level must be "open", "session" or "always".', stored: false }
  const suggested = extra.suggested ?? []
  const l = await listing($)
  if (!l.ok) return { text: l.text, stored: false }
  const minted = mintName(requested, new Set([...l.secrets.map(s => s.name), ...pendingNames]), Math.random)
  if ('error' in minted) return { text: minted.error, stored: false }
  const { name } = minted
  pendingNames.add(name)
  try {
    const base = name.slice(0, -7)
    // What the person did not type themselves needs their approval first (D24).
    let keepChoice = KEEP_RULES
    if (by === 'agent') {
      const asked = await confirm($, requestDialog({ name, description: described.text, rules: suggested, programs: programs.programs }))
      if (asked.answer !== 'approved') {
        await record($, { kind: 'request', names: [name], outcome: asked.answer, why: by })
        return { text: outcomeText('cancelled', name, '', 'stored'), stored: false }
      }
      keepChoice = asked.choice
    }
    // Every creation asks the level, whoever creates the secret (D35).
    const dialog = levelDialog({ name, description: described.text, by, ...(extra.level === undefined ? {} : { claude: extra.level as Level }) })
    const chosen = await confirm($, dialog)
    if (chosen.answer !== 'approved') {
      await record($, { kind: 'request', names: [name], outcome: chosen.answer, why: by })
      return { text: outcomeText('cancelled', name, '', 'stored'), stored: false }
    }
    const level = dialog.levels.get(chosen.choice) as Level
    // Only "Type the value, keep these rules" keeps them; they are stored with the value or not at all.
    const keep = by === 'agent' && suggested.length > 0 && keepChoice !== NO_RULES ? suggested : []
    const ws = await currentWorkspace($)
    const a = await call($, { op: 'add', name, base, description: described.text, home: ws.root, by, level, programs: programs.programs, rules: keep.map(r => ({ kind: r.kind, text: r.text })), timeoutSec: config.promptTimeoutSec }, windowMs())
    const outcome = outcomeOf(a)
    await record($, { kind: 'request', names: [name], outcome, why: by })
    if (!a.ok) return { text: outcomeText(outcome, name, `/secret add ${base} ${described.text}`, 'stored', failureText(a)), stored: false }
    const entry = secretOf(a['secret'])
    if (entry !== undefined && by === 'agent') markTold([entry])
    const kept = suggested.length === 0 ? '' : keep.length === 0 ? ' None of your suggested rules were kept.' : ` Rules kept: ${keep.map((r, i) => `${i + 1} (${r.kind}) "${r.text}"`).join('; ')}.`
    return { text: `${outcomeText('stored', name, '')} Level: ${LEVEL_WORDS[level]}.${programs.programs.length === 0 ? '' : ` Programs: ${programs.programs.join(', ')}.`}${kept}`, stored: true, name, level }
  } finally {
    pendingNames.delete(name)
  }
}

/** The result of a change that needs approval: done, or why not and the text to answer. */
type Changed = { ok: true } | { ok: false; declined: boolean; text: string }

const notChanged = (text: string): Changed => ({ ok: false, declined: false, text })
const gone = (name: string): Changed => notChanged(unknownSecret(name))
const declined = (): Changed => ({ ok: false, declined: true, text: DENIED_TEXT })

/** A helper refusal of a change, as a `Changed`: a declined touch is a refusal, anything else is told in the helper's words. */
const failed = (a: Answer, name: string, done = 'changed'): Changed => {
  if (a.ok) return { ok: true }
  if (a.error === 'unknown_secret') return gone(name)
  if (a.error === 'declined') return declined()
  if (a.error === 'timeout') return notChanged(`The person did not answer in time; nothing was ${done}.`)
  return notChanged(`${failureText(a)} Nothing was ${done}.`)
}

type Want = { description?: string; value: boolean; level?: Level; programs?: string[] }
type Made = Changed & { level?: Level }

/**
 * Changes a secret's description, value, programs or level (D24, D35). Nothing changes unless the dialog is approved and, for a value,
 * the helper's window takes one. The same dialog offers keeping the level or changing it (`offerLevel`); Claude's choices are never looser.
 */
async function changeSecret($: $, s: Secret, want: Want, who: Who, offerLevel: boolean): Promise<Made> {
  const dialog = updateDialog({
    name: s.name,
    home: s.home,
    oldDescription: s.description,
    oldBy: describedBy(s),
    newDescription: want.description,
    newValue: want.value,
    who,
    ...(want.programs === undefined ? {} : { programs: { from: s.programs, to: want.programs } }),
    level: { current: s.level, ...(want.level === undefined ? {} : { to: want.level }), offer: offerLevel },
  })
  const asked = await confirm($, dialog)
  if (asked.answer !== 'approved') {
    await record($, { kind: 'update', names: [s.name], outcome: asked.answer, why: who })
    return declined()
  }
  // The level the person settled on: their pick when the dialog offered one, else the one the change itself names.
  const picked = offerLevel ? dialog.levels.get(asked.choice) : want.level
  const level = picked !== undefined && picked !== s.level ? picked : undefined
  if (want.value) {
    const a = await call($, { op: 'set_value', name: s.name, by: who, timeoutSec: config.promptTimeoutSec }, windowMs())
    if (!a.ok) {
      await record($, { kind: 'update', names: [s.name], outcome: outcomeOf(a), why: who })
      if (a.error === 'unknown_secret') return gone(s.name)
      return { ok: false, declined: false, text: outcomeText(outcomeOf(a), s.name, `/secret set ${s.name}`, 'changed', failureText(a)) }
    }
  }
  const edit = omitUndefined({ description: want.description, level, programs: want.programs })
  if (Object.keys(edit).length > 0) {
    const a = await call($, { op: 'edit', name: s.name, by: who, ...edit }, windowMs())
    if (!a.ok) {
      await record($, { kind: 'update', names: [s.name], outcome: 'failed', why: who })
      const r = failed(a, s.name)
      return want.value && !r.ok && !r.declined ? { ...r, text: `The new value was stored, but the rest was not changed. ${r.text}` } : r
    }
  }
  await record($, { kind: 'update', names: [s.name], outcome: 'approved', why: who })
  return { ok: true, ...(level === undefined ? {} : { level }) }
}

async function removeSecret($: $, s: Secret, who: Who): Promise<Changed> {
  const asked = await confirm($, removeDialog({ name: s.name, description: s.description, by: describedBy(s), who, rules: rulesFrom(s).length }))
  if (asked.answer !== 'approved') {
    await record($, { kind: 'remove', names: [s.name], outcome: asked.answer, why: who })
    return declined()
  }
  const a = await call($, { op: 'remove', name: s.name }, windowMs())
  if (!a.ok) {
    if (a.error === 'unknown_secret') return gone(s.name)
    await record($, { kind: 'remove', names: [s.name], outcome: 'failed', why: who })
    return { ok: false, declined: a.error === 'declined', text: a.error === 'declined' ? DENIED_TEXT : `${failureText(a)} Nothing was changed; run /secret rm ${s.name} again once it works.` }
  }
  await record($, { kind: 'remove', names: [s.name], outcome: 'approved', why: who })
  return { ok: true }
}

type RuleChange = { op: 'add'; kind: RuleKind; text: unknown } | { op: 'kind'; id: number; kind: RuleKind } | { op: 'rm'; id: number }

function ruleDialog(name: string, change: RuleChange, text: string, rule: Rule | undefined, who: Who): Dialog {
  if (change.op === 'add') return ruleAddDialog({ name, kind: change.kind, text, who })
  const { text: current, kind } = rule as Rule
  if (change.op === 'kind') return ruleKindDialog({ name, id: change.id, text: current, from: kind, to: change.kind })
  return ruleRemoveDialog({ name, id: change.id, text: current, kind })
}

/** Adds, retypes or deletes one rule (D29). Every path asks first, except the person's own `/secret rule add`. The helper makes the change on the rules it holds now. */
async function changeRule($: $, s: Secret, change: RuleChange, who: Who, ask: boolean): Promise<Changed & { delta?: Delta }> {
  let text = ''
  let rule: Rule | undefined
  if (change.op === 'add') {
    const checked = checkRule(change.text)
    if ('error' in checked) return notChanged(checked.error)
    text = checked.text
    const room = addRule(rulesFrom(s), { kind: change.kind, text, by: who, at: 0 })
    if ('error' in room) return notChanged(room.error)
  } else {
    rule = rulesFrom(s).find(r => r.id === change.id)
    if (rule === undefined) return notChanged(`${s.name} has no rule ${change.id}. Call list_secrets for its rules.`)
    if (change.op === 'kind' && rule.kind === change.kind) return notChanged(`Rule ${change.id} of ${s.name} is already ${change.kind}.`)
  }
  if (ask) {
    const asked = await confirm($, ruleDialog(s.name, change, text, rule, who))
    if (asked.answer !== 'approved') {
      await record($, { kind: 'update', names: [s.name], outcome: asked.answer, why: `rule ${change.op} by ${who}` })
      return declined()
    }
  }
  const request: Request =
    change.op === 'add' ? { op: 'rule_add', name: s.name, by: who, kind: change.kind, text } : change.op === 'kind' ? { op: 'rule_kind', name: s.name, by: who, id: change.id, kind: change.kind } : { op: 'rule_remove', name: s.name, by: who, id: change.id }
  const a = await call($, request, windowMs())
  if (!a.ok) {
    await record($, { kind: 'update', names: [s.name], outcome: 'failed', why: `rule ${change.op} by ${who}` })
    return failed(a, s.name)
  }
  await record($, { kind: 'update', names: [s.name], outcome: `rule-${change.op}`, why: who })
  const delta: Delta =
    change.op === 'add'
      ? { kind: 'rule-added', name: s.name, id: typeof a['id'] === 'number' ? a['id'] : (rulesFrom(secretOf(a['secret'])).at(-1)?.id ?? 0), rule: change.kind, text }
      : change.op === 'kind'
        ? { kind: 'rule-kind', name: s.name, id: change.id, rule: change.kind }
        : { kind: 'rule-removed', name: s.name, id: change.id }
  return { ok: true, delta }
}

async function serveTool($: $, tool: string, input: unknown): Promise<ToolCallResult> {
  const f = input as Record<string, unknown>
  try {
    if (tool === 'request_secret') {
      if (typeof f['base_name'] !== 'string') return answer('base_name is required: what the credential is, for example GITHUB_TOKEN.')
      // One bad rule refuses the call before any dialog.
      const suggested = checkSuggested(f['rules'])
      if ('error' in suggested) return answer(suggested.error)
      return answer((await addSecret($, f['base_name'], f['description'], 'agent', { suggested: suggested.rules, programs: f['programs'], level: f['level'] })).text)
    }
    const l = await listing($)
    if (!l.ok) return answer(l.text)
    const ws = await currentWorkspace($)
    if (tool === 'list_secrets') {
      markTold(l.secrets)
      return answer(secretLines(l.secrets, l.grants, ws))
    }
    const name = f['name']
    if (typeof name !== 'string') return answer('name is required: the full secret name from list_secrets.')
    const s = l.secrets.find(x => x.name === name)
    if (s === undefined) return answer(unknownSecret(name))
    switch (tool) {
      case 'update_secret': {
        if (f['new_value'] !== undefined && typeof f['new_value'] !== 'boolean') return answer('new_value must be true or false.')
        const value = f['new_value'] === true
        let description: string | undefined
        if (f['description'] !== undefined) {
          const checked = checkDescription(f['description'])
          if ('error' in checked) return answer(checked.error)
          description = checked.text
        }
        // Claude may make a secret stricter, never looser (D43): refused here, before any dialog.
        let level: Level | undefined
        if (f['level'] !== undefined) {
          if (!isLevel(f['level'])) return answer('level must be "open", "session" or "always".')
          if (isWeaker(s.level, f['level'])) return answer(ONLY_PERSON_LEVEL)
          if (f['level'] !== s.level) level = f['level']
        }
        let programs: string[] | undefined
        if (f['programs'] !== undefined) {
          const checked = checkPrograms(f['programs'])
          if ('error' in checked) return answer(checked.error)
          if (widensPrograms(s.programs, checked.programs)) return answer(ONLY_PERSON_PROGRAMS)
          if (checked.programs.length !== s.programs.length || checked.programs.some(p => !s.programs.includes(p))) programs = checked.programs
        }
        if (description === undefined && !value && level === undefined && programs === undefined) {
          return answer(f['level'] === undefined && f['programs'] === undefined ? 'update_secret needs a new description, new_value: true, a level, programs, or several.' : `Nothing to change: ${name} already has that level and those programs.`)
        }
        const r = await changeSecret($, s, omitUndefined({ description, value, level, programs }), 'agent', true)
        if (r.ok) await markAfterDelta($, name, fingerprint(s))
        return answer(r.ok ? changeNote(omitUndefined({ kind: 'updated' as const, name, description: description !== undefined, value, level: r.level, programs })) : r.text)
      }
      case 'add_rule': {
        const kind = f['kind']
        if (kind !== 'block' && kind !== 'ask') return answer('kind must be "block" or "ask".')
        const r = await changeRule($, s, { op: 'add', kind, text: String(f['rule'] ?? '') }, 'agent', true)
        if (!r.ok) return answer(r.text)
        await markAfterDelta($, name, fingerprint(s))
        return answer(changeNote(r.delta as Delta))
      }
      case 'remove_secret': {
        const r = await removeSecret($, s, 'agent')
        return answer(r.ok ? changeNote({ kind: 'removed', name }) : r.text)
      }
      case 'request_grant': {
        if (isUsable(s, l.grants, ws)) return answer(`${name} is already usable here.`)
        const r = await askGrant($, s, 'agent')
        if (r.answer === 'approved') return answer(changeNote({ kind: 'granted', name }))
        if (r.answer === 'failed') return answer(r.text)
        return answer(r.answer === 'gone' ? unknownSecret(name) : DENIED_TEXT)
      }
    }
    return answer(`Unknown tool ${tool}.`)
  } catch (error) {
    logQuietly($, `${tool} failed: ${message(error)}`)
    // An error can come after the helper made the change: the state is unknown, so the answer says so.
    return answer('Could not finish because of an internal error; the change may be partial. Call list_secrets to see the current state.')
  }
}

// ---- /secret ----

const NOTHING = 'Nothing changed.'
const ONLY_PERSON = 'secret-steward: only the person can do this, by typing the command in the prompt. Claude cannot change, loosen or allow around a rule.'

/** `/secret allow` (D29): after a confirmation, the refused command the dialog showed may run once, exactly as written, for ten minutes. */
async function allowLast($: $): Promise<string> {
  // Read once, before the dialog: a command refused while it is open is a different one and gets no allowance.
  const taken = lastRefused
  if (taken === undefined) return 'No command was refused in this session.'
  const { command, refusal } = taken
  const shown = abbreviate(await $.session.redact(command))
  const rule = refusal.kind === 'rule' ? refusal.rule : undefined
  const names = refusal.kind === 'rule' ? [refusal.rule.name] : refusal.names
  const asked = await confirm($, allowDialog({ ...(rule === undefined ? {} : { rule }), command: shown }))
  if (asked.answer !== 'approved') {
    await record($, { kind: 'command', names, outcome: `allow-${asked.answer}`, why: refusalLabel(refusal) })
    return NOTHING
  }
  allowed.set(command, (await $.clock.now()) + ALLOW_MS)
  if (lastRefused === taken) lastRefused = undefined
  const why = rule === undefined ? 'the check for an unrelated host' : ruleSentence(rule)
  await record($, { kind: 'command', names, outcome: 'allow', why: refusalLabel(refusal) })
  await reminder($, `the person allowed this exact command once, for 10 minutes: ${shown} You may run it once, unchanged; any change makes it refused again.`)
  return `Allowed once, for 10 minutes: ${shown}\nIt was refused by ${why}. Claude was told it may run that exact command once.`
}

/** `fromPerson`: the person pressed Enter on the command (D24). Their `add` needs no request dialog (the level is still asked); every other change confirms. */
async function runSecretCommand($: $, args: string, fromPerson: boolean): Promise<string> {
  const cmd = parseCommand(args)
  const who: Who = fromPerson ? 'person' : 'agent'
  switch (cmd.kind) {
    case 'help':
      return HELP
    case 'error':
      return cmd.error
    case 'allow':
      return fromPerson ? allowLast($) : ONLY_PERSON
    case 'log': {
      const log = await readLog($)
      return log.slice(-cmd.n).map(logLine).join('\n') || 'The log is empty.'
    }
    case 'add': {
      const r = await addSecret($, cmd.base, cmd.description, who)
      if (!r.stored) return r.text
      return tell($, [], { kind: 'added', name: r.name as string, description: cmd.description.trim(), ...(r.level === undefined ? {} : { level: r.level }) }, `Stored ${r.name}. Claude can use it as $${r.name} in this folder.`, fromPerson)
    }
  }
  const l = await listing($)
  if (!l.ok) return l.text
  const ws = await currentWorkspace($)
  const find = (name: string) => l.secrets.find(s => s.name === name)
  const unknown = (name: string) => `no secret named ${name}.`
  const done = (r: Changed, delta: Delta, text: string): Promise<string> | string => {
    if (!r.ok) return r.declined ? NOTHING : r.text
    return tell($, l.secrets, delta, text, fromPerson)
  }
  switch (cmd.kind) {
    case 'list':
      return listText(l, ws)
    case 'rules': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      const lines = ruleLines(s, '')
      return lines.length === 0 ? `${s.name} has no rules.` : [`Rules of ${s.name}:`, ...lines].join('\n')
    }
    case 'rule-add': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      // The person's own command needs no dialog; one that came from elsewhere asks like the tool does.
      const r = await changeRule($, s, { op: 'add', kind: cmd.rule, text: cmd.text }, who, !fromPerson)
      return done(r, r.delta as Delta, `Added a ${cmd.rule} rule to ${s.name}.`)
    }
    case 'rule-kind':
    case 'rule-rm': {
      // Loosening a rule is the person's alone (D29): no other origin may do it, and the person confirms.
      if (!fromPerson) return ONLY_PERSON
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      const change: RuleChange = cmd.kind === 'rule-kind' ? { op: 'kind', id: cmd.id, kind: cmd.rule } : { op: 'rm', id: cmd.id }
      const r = await changeRule($, s, change, who, true)
      return done(r, r.delta as Delta, cmd.kind === 'rule-kind' ? `Rule ${cmd.id} of ${s.name} is now ${cmd.rule}.` : `Deleted rule ${cmd.id} of ${s.name}.`)
    }
    case 'level': {
      // Making a secret less strict is the person's alone (D43).
      if (!fromPerson) return ONLY_PERSON
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      if (cmd.level === s.level) return `${s.name} is already ${LEVEL_WORDS[s.level]}.`
      const r = await changeSecret($, s, { value: false, level: cmd.level }, who, false)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, level: cmd.level }, `${s.name} is now ${LEVEL_WORDS[cmd.level]}.`)
    }
    case 'programs': {
      if (!fromPerson) return ONLY_PERSON
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      if (cmd.programs.length === s.programs.length && cmd.programs.every(p => s.programs.includes(p))) return `${s.name} already has that program list.`
      const r = await changeSecret($, s, { value: false, programs: cmd.programs }, who, true)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, ...(r.ok && r.level !== undefined ? { level: r.level } : {}), programs: cmd.programs }, cmd.programs.length === 0 ? `${s.name} may be used with any program.` : `${s.name} may be used only with ${cmd.programs.join(', ')}.`)
    }
    case 'edit': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      const checked = checkDescription(cmd.description)
      if ('error' in checked) return checked.error
      const r = await changeSecret($, s, { description: checked.text, value: false }, who, true)
      return done(r, { kind: 'updated', name: s.name, description: true, value: false, ...(r.ok && r.level !== undefined ? { level: r.level } : {}) }, `Updated the description of ${s.name}.`)
    }
    case 'set': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      const r = await changeSecret($, s, { value: true }, who, true)
      return done(r, { kind: 'updated', name: s.name, description: false, value: true, ...(r.ok && r.level !== undefined ? { level: r.level } : {}) }, `Stored a new value for ${s.name}.`)
    }
    case 'grant': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      const repo = cmd.repo && ws.mainRoot !== null
      const r = await askGrant($, s, who, repo ? 'repo' : 'path')
      if (r.answer === 'gone') return unknownSecret(s.name)
      if (r.answer === 'failed') return r.text
      if (r.answer !== 'approved') return NOTHING
      return tell($, l.secrets, { kind: 'granted', name: s.name }, `Granted ${s.name} for ${repo ? `all worktrees of ${ws.mainRoot}` : ws.root}.`, fromPerson)
    }
    case 'revoke': {
      const reach = l.grants.filter(g => g.name === cmd.name && grantReaches(g, ws))
      const wide = reach.find(g => g.kind === 'repo')
      const asked = await confirm($, revokeDialog({ name: cmd.name, root: ws.root, who, repo: wide?.key }))
      if (asked.answer !== 'approved') {
        await record($, { kind: 'grant', names: [cmd.name], outcome: `revoke-${asked.answer}`, why: who })
        return NOTHING
      }
      const a = await call($, { op: 'revoke', name: cmd.name, workspace: ws }, windowMs())
      if (!a.ok) {
        await record($, { kind: 'grant', names: [cmd.name], outcome: 'failed', why: who })
        return a.error === 'declined' ? NOTHING : a.error === 'unknown_secret' ? unknown(cmd.name) : `${failureText(a)} Nothing changed.`
      }
      await record($, { kind: 'grant', names: [cmd.name], outcome: 'revoked', why: who })
      return tell($, l.secrets, { kind: 'revoked', name: cmd.name }, `Revoked this folder's grants for ${cmd.name}.`, fromPerson)
    }
    case 'rm': {
      const s = find(cmd.name)
      if (s === undefined) return unknown(cmd.name)
      return done(await removeSecret($, s, who), { kind: 'removed', name: s.name }, `Deleted ${s.name}.`)
    }
  }
}

/**
 * The person's own change is told to the model in a note; one that came from elsewhere answers the delta and appends nothing (D25).
 * `before`: the secrets as they were, for the fingerprint the model was last told.
 */
async function tell($: $, before: readonly Secret[], delta: Delta, done: string, fromPerson: boolean): Promise<string> {
  const was = (() => {
    const b = before.find(x => x.name === delta.name)
    return b === undefined ? undefined : fingerprint(b)
  })()
  if (!fromPerson) {
    await markAfterDelta($, delta.name, was)
    return changeNote(delta)
  }
  // Marked only once the note is in; a refused append is told by the stale note on the next prompt.
  if (await reminder($, changeNote(delta))) await markAfterDelta($, delta.name, was)
  return done
}

// ---- session start ----

async function start($: $): Promise<void> {
  for (const t of TOOLS) {
    try {
      await $.tool.register({ name: t.name, description: t.description, inputSchema: t.inputSchema, isDeferred: false })
    } catch (error) {
      logQuietly($, `registering ${t.name} failed: ${message(error)}`)
    }
  }
  try {
    await $.command.register({ name: 'secret', description: 'secret-steward: add, list, rules, rule, level, programs, allow, edit, set, grant, revoke, rm, log (never prints a value)' })
  } catch (error) {
    logQuietly($, `command registration failed: ${message(error)}`)
  }
}

export const register: Register = (on, options) => {
  config = resolveConfig(options)
  isInteractive = true
  workspace = undefined
  judged = new Map()
  answers = new Map()
  usedAt = new Map()
  refusals = 0
  lastRefused = undefined
  allowed = new Map()
  told = new Map()
  pendingNames = new Set()
  writes = Promise.resolve()
  mainTurn = undefined
  pending = new Map()
  boxes = new Map()
  waitBoxes = new Set()
  tickets = new Map()
  helperVerified = false
  update = undefined
  updateShown = undefined
  lastAnswer = undefined
  seen = new Set()
  probing = new Map()

  on('session.start', async ($, e, next) => {
    isInteractive = e.isInteractive
    try {
      await start($)
    } catch (error) {
      logQuietly($, `start failed: ${message(error)}`)
    }
    // The quick question only: `list` may open the store, and nobody asked for a secret yet.
    if (isInteractive && (await verifyHelper($, START_MS))) tellUpdate($)
    return next(e)
  }).catch(($, e, next) => next(e))

  on('prompt.compose', async ($, e, next) => {
    const r = await next(e)
    try {
      const l = await listing($)
      if (!l.ok) return { sections: [...r.sections, { id: 'secret-steward:secrets', scope: 'session' as const, text: HELPER_SECTION }] }
      const here = usable(l.secrets, l.grants, await currentWorkspace($))
      // Only a name the session has no entry for: a render for a subagent, or a re-render the conversation never saw, must not count as telling it.
      markTold(here.filter(s => !told.has(s.name)))
      return { sections: [...r.sections, { id: 'secret-steward:secrets', scope: 'session' as const, text: promptSection(here) }] }
    } catch (error) {
      logQuietly($, `prompt section failed: ${message(error)}`)
      return r
    }
  }).catch(($, e, next) => next(e))

  // A secret's description, rules, level or programs changed since this session was told (another session, a reload): one note says so (D27). Failure passes through.
  on('prompt.submit', async ($, e, next) => {
    try {
      const l = await listing($)
      if (l.ok) {
        tellUpdate($)
        await staleNotes($, usable(l.secrets, l.grants, await currentWorkspace($)), false)
      }
    } catch (error) {
      logQuietly($, `stale check failed: ${message(error)}`)
    }
    return next(e)
  }).catch(($, e, next) => next(e))

  // Fails closed where the helper is down (D56): a command that surely names a secret is refused. Any other failure passes through.
  // @ts-ignore TS2589: tsc 5.6 gives up narrowing the Bash tool.call type here; the engine's own check (claude plugin validate) passes.
  on('tool.call', BASH_NAMED, ($, e, next) => injectBash($, e as never, next as never)).catch(($, e, next) => next(e))

  // Fails closed, the documented exception: an unchecked command that names a secret goes to the person.
  // The engine's verdict comes first and a deny stands: the plugin only tightens it.
  on('tool.check', { tool: 'Bash', input: { command: CHECK_PROBE } }, async ($, e, next) => {
    // Our own `$.tool.check` of the model's command, for the engine's rules: nothing to judge, or it would judge itself forever.
    if (next.origin.plugin === PLUGIN && probing.has((e.input as { command?: unknown }).command as string)) return next(e)
    const engine = await next(e)
    if (engine.decision === 'deny') return engine
    const command = (e.input as { command?: unknown }).command
    if (typeof command !== 'string') return engine
    try {
      // The engine may check one call more than once, and a query has no id: a call is answered once and a repeat gets that answer.
      const id = (e as { tool_use_id?: string }).tool_use_id
      const live = typeof id === 'string' && id !== ''
      const key = JSON.stringify([id, command])
      let answered = live ? answers.get(key) : undefined
      if (answered === undefined) {
        answered = checkCommand($, e as CheckEvent, engine, command, live) as Promise<CheckAnswer>
        if (live) {
          if (answers.size >= CACHE_MAX) answers.delete(answers.keys().next().value as string)
          answers.set(key, answered)
          answered.catch(() => answers.delete(key))
        }
      }
      const found = await answered
      return found === undefined ? engine : { decision: found.decision, reason: found.reason }
    } catch {
      return { decision: 'ask' as const, reason: couldNotCheckReason(findNames(command)) }
    }
  }).catch(($, e) => ({
    decision: 'ask' as const,
    reason: couldNotCheckReason(findNames(String((e.input as { command?: unknown }).command ?? ''))),
  }))

  // Auto mode reviewed the model's call, not the one a hook rewrote, and refuses the rewritten one: it goes to
  // the person instead. Answering allow would skip auto mode's review of the whole command.
  on('tool.judge', { tool: 'Bash', input: { command: NAME_PROBE } }, async ($, e, next) => {
    const command = (e.input as { command?: unknown }).command
    if (typeof command !== 'string') return next(e)
    const run = unwrapCommand(command)
    if (run === undefined || run.names.length === 0) return next(e)
    return { decision: 'ask' as const, reason: autoModeReason(run.names) }
  }).catch(($, e, next) => next(e))

  on('tool.run', BASH_NAMED, async ($, e, next) => {
    let r: ToolCallResult
    try {
      r = await next(e)
    } finally {
      stopWaiting($, (e as { tool_use_id?: string }).tool_use_id)
    }
    // After the call: a deny means the shell never started. An error result means it did, so it counts as used.
    // The helper masks the output itself; nothing is scrubbed here.
    try {
      const used = r.deny !== undefined ? [] : wrappedNames(e.command)
      const now = await $.clock.now()
      for (const [n, at] of usedAt) if (now - at >= USED_ROW_EVERY_MS) usedAt.delete(n)
      const fresh = used.filter(n => !usedAt.has(n))
      for (const n of fresh) usedAt.set(n, now)
      if (fresh.length > 0) $.ui.log(usedLine(fresh))
    } catch (error) {
      logQuietly($, `used line failed: ${message(error)}`)
    }
    return r
  }).catch(($, e, next) => next(e))

  // The generated types know only a registered tool's literal name; the runtime matcher is a plain string, so it is cast
  // (and the cast avoids a type instantiation too deep for tsc, TS2589).
  for (const t of TOOLS) on('tool.run', { tool: toolFull(t.name) } as unknown as { tool: 'Bash' }, ($, e) => serveTool($, t.name, e))

  on('command.run', { command: 'secret' }, async ($, e) => {
    try {
      lastAnswer = await runSecretCommand($, e.args, e.origin?.kind === 'composer')
      return { text: lastAnswer }
    } catch (error) {
      logQuietly($, `command failed: ${message(error)}`)
      return { text: 'secret-steward: the command failed and the change may be partial. Run /secret list to see the current state; the log has the error.' }
    }
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      mainTurn = e.turnId
      // Boxes left by calls that never ran (denied after the check) go with the turn that made them.
      for (const id of [...waitBoxes]) stopWaiting($, id)
    }
    return next(e)
  }).catch(($, e, next) => next(e))

  // Only for a question we asked, found by its whole text: another dialog never gets our card.
  on('ui.render', { component: 'AskUserQuestion' }, async ($, e, next) => {
    const first = e.props.questions[0] as { question?: unknown } | undefined
    const open = typeof first?.question === 'string' ? pending.get(first.question) : undefined
    if (open === undefined) return next(e)
    open.drawn = true
    // Every open call's row was drawn on this surface: the box says it all, and the dialog keeps only the question and the command.
    const boxed = open.ids.size > 0 && [...open.ids].every(id => boxes.get(id)?.surfaces.has(e.surface) === true)
    const question = boxed ? open.boxed : open.short
    const props = { ...e.props, questions: [{ ...first, question }, ...e.props.questions.slice(1)] }
    const inner = await next({ ...e, props })
    return boxed ? inner : drawCard($, e, open.card, inner)
  }).catch(($, e, next) => next(e))

  // The box goes under the engine's own row of the call that is waiting for the person; mobile folds that row to one quiet line.
  on('ui.render', { component: 'ToolUse' }, async ($, e, next) => {
    const box = boxes.get(e.props.tool_use_id)
    if (box === undefined || e.surface === 'mobile') return next(e)
    const row = await next(e)
    // The dialog may have closed while the engine drew the row.
    if (boxes.get(e.props.tool_use_id) !== box) return row
    const tree = drawBox($, e, box.rows, row)
    // Marked only now the tree stands: the dialog drops its card only for a box that was drawn.
    if (!box.surfaces.has(e.surface)) {
      box.surfaces.add(e.surface)
      box.drawn()
      redraw($)
    }
    return tree
  }).catch(($, e, next) => next(e))

  // Colours and the reminder of an update are for the person only: the row's stored text, which the model reads, is untouched.
  on('ui.render', { component: 'CommandOutput' }, async ($, e, next) => {
    if (e.props.command !== 'secret' || e.props.isErrored) return next(e)
    const text = e.props.text.replace(/^secret-steward: /, '')
    const rows = listRows(text)
    const row = rows === undefined ? await next(e) : drawList($, e, rows)
    return update === undefined || text !== lastAnswer?.replace(/^secret-steward: /, '') ? row : drawTip($, e, updateTip(update), row)
  }).catch(($, e, next) => next(e))

  // A folded group has no row for the waiting call: unfold it so the box shows.
  on('ui.render', { component: 'ToolGroup' }, ($, e, next) =>
    e.surface !== 'mobile' && e.props.calls.some(c => c.tool_use_id !== undefined && boxes.has(c.tool_use_id)) ? next({ ...e, props: { ...e.props, isExpanded: true } }) : next(e),
  ).catch(($, e, next) => next(e))
}
