// Every change to a secret or a grant: the dialog first, then the helper.
import { changeNote, type Delta } from './lib/changes.js'
import { checkDescription } from './lib/describe.js'
import { type Dialog, GRANT_REPO, grantDialog, KEEP_RULES, levelDialog, NO_RULES, removeDialog, ruleAddDialog, ruleKindDialog, ruleRemoveDialog, updateDialog, type Who } from './lib/dialogs.js'
import { type Answer, type Request, secretOf } from './lib/helper.js'
import type { LogEntry } from './lib/log.js'
import { mintName } from './lib/names.js'
import { checkPrograms, type Grant, isLevel, isUsable, type Level, type Rule, type Secret } from './lib/registry.js'
import { addRule, checkRule, LEVEL_WORDS, type RuleKind, secretState, type Suggested } from './lib/rules.js'
import { DENIED_TEXT, denyGrant, unknownSecret } from './lib/text.js'
import { type $, omitUndefined, record, session } from './engine.js'
import { closeRequest, showRequest } from './request.js'
import { call, currentWorkspace, failureText, listing, windowMs } from './steward.js'
import { markTold, reminder } from './told.js'

type Outcome = 'stored' | 'cancelled' | 'timeout' | 'failed'
let pendingNames = new Set<string>()

/**
 * Shows a confirmation dialog and answers the option the person chose, or undefined when they did not approve: that is logged here,
 * as `entry` with its outcome. The safe option is first, so only a later option approves; a dismissed dialog is a refusal (D24).
 */
export async function confirm($: $, dialog: Dialog, entry: Omit<LogEntry, 'at'>): Promise<string | undefined> {
  let refused = 'denied'
  try {
    const choice = await $.ui.ask(dialog.question, { options: dialog.options, header: 'Secret' })
    if (dialog.options.slice(1).includes(choice)) return choice
  } catch {
    refused = 'dismissed'
  }
  await record($, { ...entry, outcome: `${entry.outcome}${refused}` })
  return undefined
}

type Granted = { answer: 'approved'; scope: 'path' | 'repo' } | { answer: 'denied' | 'gone' } | { answer: 'failed'; text: string }

/** The grant dialog (D6): asks, and has the helper store the grant when approved. `only` is the scope the person chose in `/secret grant`. */
export async function askGrant($: $, s: Secret, who: Who, only?: 'path' | 'repo'): Promise<Granted> {
  const ws = await currentWorkspace($)
  const dialog = grantDialog({ name: s.name, description: s.description, home: s.home, root: ws.root, hasMain: ws.mainRoot !== null, who, by: s.describedBy, only })
  const choice = await confirm($, dialog, { kind: 'grant', names: [s.name], outcome: '', why: who })
  if (choice === undefined) return { answer: 'denied' }
  const scope = choice === GRANT_REPO && ws.mainRoot !== null ? 'repo' : 'path'
  const key = scope === 'repo' ? (ws.mainRoot as string) : ws.root
  // A protected secret may ask for a touch before the helper stores the grant.
  // The helper refuses a grant that Claude asked for: the person's approval in the dialog above is the decision, so it is theirs.
  const a = await call($, { op: 'grant', name: s.name, by: 'person', key, kind: scope }, windowMs())
  if (!a.ok) {
    // The secret may have been removed while the dialog was open: no grant row for a name that is gone.
    if (a.error === 'unknown_secret') return { answer: 'gone' }
    await record($, { kind: 'grant', names: [s.name], outcome: refusedAs(a), why: who })
    return a.error === 'declined' ? { answer: 'denied' } : { answer: 'failed', text: failureText(a) }
  }
  await record($, { kind: 'grant', names: [s.name], outcome: scope, why: who })
  return { answer: 'approved', scope }
}

/** Asks for each secret not usable here. Returns a refusal text, or undefined when all may run. */
export async function ensureGrants($: $, wanted: readonly Secret[], grants: readonly Grant[]): Promise<string | undefined> {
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

const outcomeOf = (a: Answer): Outcome => (a.ok ? 'stored' : a.error === 'declined' ? 'cancelled' : a.error === 'timeout' ? 'timeout' : 'failed')

/** How a change the helper did not make is logged: a touch or a value the person declined is `denied`, like a dialog. */
export const refusedAs = (a: Answer & { ok: false }): string => (a.error === 'declined' ? 'denied' : a.error === 'timeout' ? 'timeout' : 'failed')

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

type Added = { text: string; stored: boolean; name?: string }

/** A new secret: the description, programs and rules are checked here, the person approves (Claude's request) and chooses the level, and the helper takes the value in its own window (D4, D20, D35). */
export async function addSecret($: $, requested: string, description: unknown, by: Who, extra: { suggested?: readonly Suggested[]; programs?: unknown; level?: unknown; callId?: string } = {}): Promise<Added> {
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
    const refused = { kind: 'request' as const, names: [name], outcome: '', why: by }
    let keepChoice: string | undefined = KEEP_RULES
    if (by === 'agent') {
      const asked = omitUndefined({ name, description: described.text, level: extra.level as Level | undefined, programs: programs.programs, rules: suggested })
      keepChoice = await confirm($, await showRequest($, asked, extra.callId), refused)
      if (keepChoice === undefined) return { text: outcomeText('cancelled', name, ''), stored: false }
    }
    // Every creation asks the level, whoever creates the secret (D35).
    const dialog = levelDialog({ name, ...(extra.level === undefined ? {} : { claude: extra.level as Level }) })
    const chosen = await confirm($, dialog, refused)
    if (chosen === undefined) return { text: outcomeText('cancelled', name, ''), stored: false }
    const level = dialog.levels.get(chosen) as Level
    // Only "Type the value, keep these rules" keeps them; they are stored with the value or not at all.
    const keep = by === 'agent' && suggested.length > 0 && keepChoice !== NO_RULES ? suggested : []
    const ws = await currentWorkspace($)
    const a = await call($, { op: 'add', name, base, description: described.text, home: ws.root, by, level, programs: programs.programs, rules: keep.map(r => ({ kind: r.kind, text: r.text })), timeoutSec: session.config.promptTimeoutSec }, windowMs())
    const outcome = outcomeOf(a)
    await record($, { kind: 'request', names: [name], outcome: a.ok ? outcome : refusedAs(a), why: by })
    if (!a.ok) return { text: outcomeText(outcome, name, `/secret add ${base} ${described.text}`, 'stored', failureText(a)), stored: false }
    const entry = secretOf(a['secret'])
    if (entry !== undefined && by === 'agent') markTold([entry])
    const kept = suggested.length === 0 ? '' : keep.length === 0 ? ' None of your suggested rules were kept.' : ` Rules kept: ${keep.map((r, i) => `${i + 1} (${r.kind}) "${r.text}"`).join('; ')}.`
    return { text: `${outcomeText('stored', name, '')} Level: ${LEVEL_WORDS[level]}.${programs.programs.length === 0 ? '' : ` Programs: ${programs.programs.join(', ')}.`}${kept}`, stored: true, name }
  } finally {
    closeRequest($, extra.callId)
    pendingNames.delete(name)
  }
}

/** The result of a change that needs approval: done, or why not and the text to answer. */
export type Changed = { ok: true } | { ok: false; declined: boolean; text: string }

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
export async function changeSecret($: $, s: Secret, want: Want, who: Who, offerLevel: boolean): Promise<Made> {
  const dialog = updateDialog({
    name: s.name,
    home: s.home,
    oldDescription: s.description,
    oldBy: s.describedBy,
    newDescription: want.description,
    newValue: want.value,
    who,
    ...(want.programs === undefined ? {} : { programs: { from: s.programs, to: want.programs } }),
    level: { current: s.level, ...(want.level === undefined ? {} : { to: want.level }), offer: offerLevel },
  })
  const choice = await confirm($, dialog, { kind: 'update', names: [s.name], outcome: '', why: who })
  if (choice === undefined) return declined()
  // The level the person settled on: their pick when the dialog offered one, else the one the change itself names.
  const picked = offerLevel ? dialog.levels.get(choice) : want.level
  const level = picked !== undefined && picked !== s.level ? picked : undefined
  if (want.value) {
    const a = await call($, { op: 'set_value', name: s.name, by: who, timeoutSec: session.config.promptTimeoutSec }, windowMs())
    if (!a.ok) {
      await record($, { kind: 'update', names: [s.name], outcome: refusedAs(a), why: who })
      if (a.error === 'unknown_secret') return gone(s.name)
      return { ok: false, declined: false, text: outcomeText(outcomeOf(a), s.name, `/secret set ${s.name}`, 'changed', failureText(a)) }
    }
  }
  const edit = omitUndefined({ description: want.description, level, programs: want.programs })
  if (Object.keys(edit).length > 0) {
    const a = await call($, { op: 'edit', name: s.name, by: who, ...edit }, windowMs())
    if (!a.ok) {
      await record($, { kind: 'update', names: [s.name], outcome: `${want.value ? 'value stored, rest ' : ''}${refusedAs(a)}`, why: who })
      const r = failed(a, s.name)
      // Not `declined`: the value did change, so the answer may not be that nothing did.
      return want.value && !r.ok ? { ok: false, declined: false, text: `The new value was stored, but the rest was not changed. ${a.error === 'declined' ? 'The person declined it.' : r.text}` } : r
    }
  }
  await record($, { kind: 'update', names: [s.name], outcome: 'approved', why: who })
  return { ok: true, ...(level === undefined ? {} : { level }) }
}

export async function removeSecret($: $, s: Secret, who: Who): Promise<Changed> {
  const dialog = removeDialog({ name: s.name, description: s.description, by: s.describedBy, who, rules: s.rules.length })
  if ((await confirm($, dialog, { kind: 'remove', names: [s.name], outcome: '', why: who })) === undefined) return declined()
  const a = await call($, { op: 'remove', name: s.name }, windowMs())
  if (!a.ok) {
    if (a.error === 'unknown_secret') return gone(s.name)
    await record($, { kind: 'remove', names: [s.name], outcome: refusedAs(a), why: who })
    return { ok: false, declined: a.error === 'declined', text: a.error === 'declined' ? DENIED_TEXT : `${failureText(a)} Nothing was changed; run /secret rm ${s.name} again once it works.` }
  }
  await record($, { kind: 'remove', names: [s.name], outcome: 'approved', why: who })
  return { ok: true }
}

export type RuleChange = { op: 'add'; kind: RuleKind; text: unknown } | { op: 'kind'; id: number; kind: RuleKind } | { op: 'rm'; id: number }

function ruleDialog(name: string, change: RuleChange, text: string, rule: Rule | undefined, who: Who): Dialog {
  if (change.op === 'add') return ruleAddDialog({ name, kind: change.kind, text, who })
  const { text: current, kind } = rule as Rule
  if (change.op === 'kind') return ruleKindDialog({ name, id: change.id, text: current, from: kind, to: change.kind })
  return ruleRemoveDialog({ name, id: change.id, text: current, kind })
}

/** Adds, retypes or deletes one rule (D29). Every path asks first, except the person's own `/secret rule add`. The helper makes the change on the rules it holds now. */
export async function changeRule($: $, s: Secret, change: RuleChange, who: Who, ask: boolean): Promise<Changed & { delta?: Delta }> {
  let text = ''
  let rule: Rule | undefined
  if (change.op === 'add') {
    const checked = checkRule(change.text)
    if ('error' in checked) return notChanged(checked.error)
    text = checked.text
    const room = addRule(s.rules, { kind: change.kind, text, by: who, at: 0 })
    if ('error' in room) return notChanged(room.error)
  } else {
    rule = s.rules.find(r => r.id === change.id)
    if (rule === undefined) return notChanged(`${s.name} has no rule ${change.id}. Call list_secrets for its rules.`)
    if (change.op === 'kind' && rule.kind === change.kind) return notChanged(`Rule ${change.id} of ${s.name} is already ${change.kind}.`)
  }
  const entry = { kind: 'update' as const, names: [s.name], outcome: '', why: `rule ${change.op} by ${who}` }
  if (ask && (await confirm($, ruleDialog(s.name, change, text, rule, who), entry)) === undefined) return declined()
  const request: Request =
    change.op === 'add' ? { op: 'rule_add', name: s.name, by: who, kind: change.kind, text } : change.op === 'kind' ? { op: 'rule_kind', name: s.name, by: who, id: change.id, kind: change.kind } : { op: 'rule_remove', name: s.name, by: who, id: change.id }
  const a = await call($, request, windowMs())
  if (!a.ok) {
    await record($, { kind: 'update', names: [s.name], outcome: refusedAs(a), why: entry.why })
    return failed(a, s.name)
  }
  await record($, { kind: 'update', names: [s.name], outcome: `rule-${change.op}`, why: who })
  const delta: Delta =
    change.op === 'add'
      ? { kind: 'rule-added', name: s.name, id: typeof a['id'] === 'number' ? a['id'] : (secretOf(a['secret'])?.rules.at(-1)?.id ?? 0), rule: change.kind, text }
      : change.op === 'kind'
        ? { kind: 'rule-kind', name: s.name, id: change.id, rule: change.kind }
        : { kind: 'rule-removed', name: s.name, id: change.id }
  return { ok: true, delta }
}

export function resetSecrets(): void {
  pendingNames = new Set()
}
