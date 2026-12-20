// The answer of `tool.check` for one command: the helper guard, the engine's rules, the judges, refusals and the one-time allowance.
import { allowDialog } from './lib/dialogs.js'
import { digestBlock } from './lib/digest.js'
import type { Unread } from './lib/files.js'
import { KEYCHAIN_READ, mentionsHelper, unwrapCommand } from './lib/helper.js'
import { findNames } from './lib/names.js'
import type { Secret } from './lib/registry.js'
import { abbreviate, type Refusal, refusalLabel, refusalReason, ruleSentence, rulesOf } from './lib/rules.js'
import { ALLOWED_WARNING, composeAskReason, couldNotCheckReason, HELPER_MENTION, keychainReason, unreadNote, warningLines } from './lib/text.js'
import { type CheckAnswer, type CheckEvent, settle, shownCommand, showWhileWaiting, warn } from './approval.js'
import { type $, logQuietly, omitUndefined, record, session } from './engine.js'
import { askDigest, cacheKey, type Checked, judgeCommand, logWhy, NO_FILES, ruleFiles, ruleLogOf, type Sources } from './judging.js'
import { confirm } from './secrets.js'
import { listing, strictest } from './steward.js'
import { reminder } from './told.js'
import { type Ticketed, tickets } from './wrap.js'

const CACHE_MAX = 200
// A command names a secret (tool.call, tool.run), or touches the store, the helper or one of its names (tool.check).
export const CHECK_PROBE = /claude-secret-input|secret-steward|\bsecurity\b|\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/

let judged = new Map<string, Checked>()
// The answer of each real tool.check by its tool_use_id and command (bounded): a repeated check of one call changes nothing a
// second time, and a command rewritten under the same id is judged again.
let answers = new Map<string, Promise<CheckAnswer>>()
// Refusals in a row (D29), reset by any check that is not refused. The last refused command is what `/secret run-once` lets run once.
let refusals = 0
// `sources`: the files it was judged with. `by`: who wrote the rule it broke.
let lastRefused: { command: string; names: readonly string[]; sources: Sources; refusal: Refusal; by?: 'agent' | 'person' } | undefined
// The scripts the agent was told about, by name.
let unreadTold = new Set<string>()
// Exact command text -> the time its one-time allowance ends, and the files it was given for.
let allowed = new Map<string, { until: number; files: string }>()
// The model's commands this plugin is asking Claude Code's own rules about right now: its own hook passes those through (no recursion).
export let probing = new Map<string, number>()
const ALLOW_MS = 10 * 60_000

/** True once, when the person allowed exactly this command with these files (`/secret run-once`) and the ten minutes have not passed. */
async function consumeAllowance($: $, command: string, files: string): Promise<boolean> {
  const given = allowed.get(command)
  if (given === undefined) return false
  allowed.delete(command)
  return given.files === files && given.until > (await $.clock.now())
}

async function refuse($: $, command: string, names: readonly string[], sources: Sources, c: Checked, live: boolean, secrets: readonly Secret[]): Promise<CheckAnswer> {
  const r = c.refusal as Refusal
  // A check that is not a real call (no tool_use_id) answers the same but leaves no trace: no count, no last refused, no row.
  if (live) {
    refusals += 1
    const by = r.kind === 'rule' ? secrets.find(s => s.name === r.rule.name)?.rules.find(x => x.id === r.rule.id)?.by : undefined
    lastRefused = { command, names, sources, refusal: r, ...(by === undefined ? {} : { by }) }
    await record($, omitUndefined({ kind: 'check' as const, names: [...names], outcome: 'refuse', why: refusalLabel(r), jev: c.jev, haiku: c.haiku, rules: ruleLogOf(c), foreign: c.foreign }))
    logQuietly($, r.kind === 'rule' ? `refused: breaks rule ${r.rule.id} of ${r.rule.name}` : `refused: sends ${names.join(', ')} to an unrelated host`)
  }
  // No dialog: a refused command is never approvable by a prompt (D29).
  return { decision: 'deny' as const, reason: refusalReason(r, Math.max(1, refusals), session.isInteractive, secrets) }
}

/** A command that reads the secret store by hand goes to the person. Written to the log once per real call. */
async function keychainAsk($: $, command: string, names: string[], secrets: Secret[], live: boolean): Promise<CheckAnswer> {
  if (live) await logKeychain($, names)
  return { decision: 'ask', reason: keychainReason(), ask: { names, command, secrets, rules: [], keychain: true } }
}

async function logKeychain($: $, names: string[]): Promise<void> {
  refusals = 0
  await record($, { kind: 'check', names, outcome: 'ask', why: 'reads the secret store' })
}

/**
 * What a check came to. `warnings` is what the helper is told when the command runs: undefined when no judge looked at it, and then it
 * is told nothing and its window says that the checks did not run. `approved`: the same once the person approved in the plugin's own
 * dialog, which already showed them the rest.
 */
type Found = { answer: CheckAnswer; warnings?: string[]; approved?: string[] }

/**
 * `live`: the check of a real call (it has a tool_use_id). A query or an unidentified check judges and answers but changes nothing.
 * `command` is the model's own command, never our wrapper. `wrapped`: the call's ticket, when the plugin wrapped it.
 */
async function checkBash($: $, command: string, live: boolean, wrapped: Ticketed | undefined): Promise<Found> {
  const isRead = KEYCHAIN_READ.test(command)
  const l = await listing($)
  if (!l.ok) {
    // A Keychain read needs no helper to be seen. A wrapped command was checked while the helper could still answer; one that cannot
    // be checked now goes to the person.
    if (wrapped === undefined) return { answer: isRead ? await keychainAsk($, command, [], [], live) : undefined }
    if (!isRead) return { answer: { decision: 'ask', reason: couldNotCheckReason(wrapped.names) } }
    return { answer: { decision: 'ask', reason: composeAskReason({ names: wrapped.names, rules: [], keychain: true, couldNot: 'leak' }) } }
  }
  const names = findNames(command).filter(n => l.secrets.some(s => s.name === n))
  const secrets = names.map(n => l.secrets.find(s => s.name === n) as Secret)
  const hasRules = rulesOf(secrets, names).length > 0
  // A Keychain-read token in a comment must not turn a refusal into a dialog: with rules in play, judge first (D29).
  if (isRead && !hasRules) return { answer: await keychainAsk($, command, names, secrets, live) }
  if (names.length === 0) return { answer: undefined }
  // Only a command with rules to check has its files read.
  const sources = hasRules ? await ruleFiles($, command, names) : NO_FILES
  if (live && (await consumeAllowance($, command, sources.key))) {
    refusals = 0
    await record($, { kind: 'check', names, outcome: 'allowed', why: 'allowed once by the person' })
    return { answer: isRead ? await keychainAsk($, command, names, secrets, live) : undefined, warnings: [ALLOWED_WARNING] }
  }
  const key = cacheKey(command, secrets, sources)
  let checked = judged.get(key)
  if (checked === undefined) {
    checked = await judgeCommand($, command, secrets, names, sources.files)
    // A refusal gets no digest and no dialog. A failed check is not remembered: the next call tries again.
    if (checked.action === 'ask' && checked.couldNot === undefined) checked.digest = await askDigest($, command, names)
    remember(key, checked)
  }
  if (checked.action === 'refuse') return { answer: await refuse($, command, names, sources, checked, live, secrets) }
  if (live) refusals = 0
  // Once per cached verdict: a query that filled the cache leaves the entry for the real call.
  if (live && !checked.logged && !(isRead && checked.action === 'run')) {
    checked.logged = true
    await record($, omitUndefined({ kind: 'check' as const, names, outcome: checked.action, jev: checked.jev, haiku: checked.haiku, why: logWhy(checked), rules: ruleLogOf(checked), digest: checked.action === 'ask' && checked.couldNot === undefined ? checked.digest !== undefined : undefined }))
  }
  if (checked.action === 'run' && !isRead) return { answer: undefined, warnings: [] }
  if (isRead && live) await logKeychain($, names)
  const ask = omitUndefined({ names, command, secrets, leak: checked.leakAsk ? { why: checked.why } : undefined, rules: checked.asks, keychain: isRead, couldNot: checked.couldNot, digest: checked.digest, unread: sources.unread.length === 0 ? undefined : sources.unread })
  if (live) await tellUnread($, sources.unread)
  return {
    answer: { decision: 'ask', reason: composeAskReason({ ...ask, digest: checked.digest && digestBlock(checked.digest) }), ask },
    warnings: warningLines(ask),
    approved: warningLines(omitUndefined({ names, rules: [], couldNot: checked.couldNot })),
  }
}

/** The agent does not see the box: one note for each script tells it how to make the next command one that can be checked. */
async function tellUnread($: $, unread: readonly Unread[]): Promise<void> {
  const fresh = unread.filter(u => !unreadTold.has(u.name))
  // Marked only once the note is in: a failed one is tried again next time.
  if (fresh.length > 0 && (await reminder($, unreadNote(fresh)))) for (const u of fresh) unreadTold.add(u.name)
}

function remember(key: string, checked: Checked): void {
  if (checked.couldNot !== undefined) return
  if (judged.size >= CACHE_MAX) judged.delete(judged.keys().next().value as string)
  judged.set(key, checked)
}

/** The verdict the engine gave, or the one the engine's own rules gave for the model's command when they are the stricter. */
type Verdict3 = { decision: 'allow' | 'ask' | 'deny'; reason?: string }

const PROBE_FAILED = 'secret-steward: could not ask Claude Code whether its own rules allow the command this call runs; approve only if it should run.'

/**
 * The verdict of the engine's own rules (permission rules, modes, `tool.check` hooks) for the model's own command: the wrapper hides it
 * from them. A failed probe is an ask. PreToolUse hooks are not asked: `$.tool.check` runs none, so those see only the wrapped command.
 */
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
  const { answer: a, warnings, approved = warnings } = await checkBash($, original, live, wrapped)
  if (a?.decision === 'deny') return { decision: 'deny', reason: a.reason }
  // A query (no tool_use_id) is not a run: it tells the helper nothing.
  const ticket = live ? wrapped?.ticket : undefined
  const tell = async (lines: string[] | undefined): Promise<void> => {
    if (ticket !== undefined && lines !== undefined) await warn($, ticket, lines)
  }
  if (a === undefined) {
    await tell(warnings)
    return standing
  }
  const ask = a.ask
  const level = wrapped === undefined || ask === undefined ? undefined : strictest(ask.secrets, Object.values(wrapped.levels))
  if (ask !== undefined && ticket !== undefined && level === 'always') {
    // An `always` secret asks for a touch on every run: what the judges found goes to the helper's window, never to a second dialog.
    await tell(warnings)
    // The reading of the secret store by hand is not a judge's finding: it still goes to the person.
    if (ask.keychain) return { decision: 'ask', reason: keychainReason() }
    showWhileWaiting($, e, ask)
    return standing
  }
  const settled = await settle($, e, verdict.decision, a, live)
  if (settled === undefined) {
    await tell(approved)
    return standing
  }
  if (settled.decision !== 'deny') await tell(warnings)
  return { decision: settled.decision, reason: settled.reason }
}

/** The same guards for Monitor, which runs a shell command too. It never runs one that names a secret (`refuseMonitor`), so nothing is judged. */
async function checkMonitor($: $, e: CheckEvent, engine: Verdict3, command: string, live: boolean): Promise<CheckAnswer> {
  if (mentionsHelper(command)) return { decision: 'deny', reason: HELPER_MENTION }
  if (!KEYCHAIN_READ.test(command)) return undefined
  return settle($, e, engine.decision, await keychainAsk($, command, [], [], live), live)
}

/** `/secret run-once` (D29): after a confirmation, the refused command the dialog showed may run once, exactly as written and with the same scripts (those that could be read), for ten minutes. */
export async function allowLast($: $): Promise<string> {
  // Read once, before the dialog: a command refused while it is open is a different one and gets no allowance.
  const taken = lastRefused
  if (taken === undefined) return 'No command was refused in this session.'
  const { command, refusal } = taken
  const rule = refusal.kind === 'rule' ? refusal.rule : undefined
  const names = refusal.kind === 'rule' ? [refusal.rule.name] : refusal.names
  let drawn: string
  try {
    drawn = (await shownCommand($, taken.names, command)).shown
  } catch {
    return 'The helper could not mask the command, so it cannot be shown. Nothing changed.'
  }
  const dialog = allowDialog({ ...(rule === undefined ? {} : { rule: { ...rule, ...(taken.by === undefined ? {} : { by: taken.by }) } }), command: drawn, isComplete: taken.sources.isComplete })
  if ((await confirm($, dialog, { kind: 'command', names, outcome: 'allow-', why: refusalLabel(refusal) })) === undefined) return 'The command stays refused.'
  // The note and the answer are for Claude too, so they are redacted.
  const shown = abbreviate(await $.session.redact(command))
  allowed.set(command, { until: (await $.clock.now()) + ALLOW_MS, files: taken.sources.key })
  if (lastRefused === taken) lastRefused = undefined
  const why = rule === undefined ? 'the check for an unrelated host' : ruleSentence(rule)
  await record($, { kind: 'command', names, outcome: 'allow', why: refusalLabel(refusal) })
  await reminder($, `the person allowed this exact command once, for 10 minutes: ${shown} You may run it once, unchanged; any change to it, or to a script of it that was read, makes it refused again.`)
  return `Allowed once, for 10 minutes: ${shown}\nIt was refused by ${why}. Claude was told it may run that exact command once.`
}

export function resetCheck(): void {
  judged = new Map()
  refusals = 0
  lastRefused = undefined
  unreadTold = new Set()
  allowed = new Map()
  probing = new Map()
  answers = new Map()
}

async function checkCall($: $, e: CheckEvent, engine: Verdict3, command: string, live: boolean, tool: 'Bash' | 'Monitor'): Promise<CheckAnswer> {
  return tool === 'Bash' ? checkCommand($, e, engine, command, live) : checkMonitor($, e, engine, command, live)
}

/** The engine may check one call more than once, and a query has no id: a call is answered once and a repeat gets that answer. */
export async function checkOnce($: $, e: CheckEvent, engine: Verdict3, command: string, tool: 'Bash' | 'Monitor'): Promise<CheckAnswer> {
  const id = e.tool_use_id
  if (id === undefined || id === '') return checkCall($, e, engine, command, false, tool)
  const key = JSON.stringify([id, command])
  const earlier = answers.get(key)
  if (earlier !== undefined) return earlier
  const answered = checkCall($, e, engine, command, true, tool)
  if (answers.size >= CACHE_MAX) answers.delete(answers.keys().next().value as string)
  answers.set(key, answered)
  answered.catch(() => answers.delete(key))
  return answered
}
