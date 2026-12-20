// Every change to a secret or where it works: the helper asks the person in its own window, and answers.
import { changeNote, type Delta } from './lib/changes.js'
import { checkDescription } from './lib/describe.js'
import { type Answer, type Request, secretOf } from './lib/helper.js'
import { checkPrograms, type Grant, isLevel, isUsable, type Secret, type Who } from './lib/registry.js'
import { checkRule, LEVEL_WORDS, RULES_MAX, type RuleKind, secretState, type Suggested } from './lib/rules.js'
import { denyGrant, notDone, unknownSecret } from './lib/text.js'
import { type $, omitUndefined } from './engine.js'
import { call, currentWorkspace, failureText, listing, WINDOW_MS } from './steward.js'
import { markTold, reminder } from './told.js'

/** A change that was made, with the helper's answer, or why not in the words of whoever asked for it. */
export type Changed = { ok: true; answer: Extract<Answer, { ok: true }> } | { ok: false; text: string }

const refused = (text: string): Changed => ({ ok: false, text })

/** Sends one change. The question, the person's answer and the change itself are the helper's. */
export async function change($: $, request: Request, who: Who): Promise<Changed> {
  const a = await call($, request, WINDOW_MS)
  if (a.ok) return { ok: true, answer: a }
  if (a.error === 'unknown_secret' && 'name' in request) return refused(unknownSecret(request.name, who))
  return refused(notDone(a.error, failureText(a), who))
}

type Extra = { suggested?: readonly Suggested[]; programs?: unknown; level?: unknown }
type Added = { text: string; stored?: Secret }

/** A new secret: one window shows the request, and takes the level, the rules to keep and the value (D4, D20, D35). */
export async function addSecret($: $, requested: string, description: unknown, by: Who, extra: Extra = {}): Promise<Added> {
  const described = checkDescription(description)
  if ('error' in described) return { text: described.error }
  const programs = checkPrograms(extra.programs)
  if ('error' in programs) return { text: programs.error }
  const { level } = extra
  if (level !== undefined && !isLevel(level)) return { text: 'level must be "open", "session" or "always".' }
  const l = await listing($)
  if (!l.ok) return { text: l.text }
  const suggested = extra.suggested ?? []
  const ws = await currentWorkspace($)
  const r = await change($, omitUndefined({ op: 'add' as const, base: requested, description: described.text, home: ws.root, by, level, programs: programs.programs, rules: suggested.map(x => ({ kind: x.kind, text: x.text })) }), by)
  if (!r.ok) return { text: r.text }
  const stored = secretOf(r.answer['secret'])
  if (stored === undefined) return { text: 'The secret was stored. Call list_secrets for its name.' }
  if (by === 'agent') markTold([stored])
  const kept = suggested.length === 0 ? '' : stored.rules.length === 0 ? ' None of your suggested rules were kept.' : ` Rules kept: ${stored.rules.map(x => `${x.id} (${x.kind}) "${x.text}"`).join('; ')}.`
  const only = stored.programs.length === 0 ? '' : ` Programs: ${stored.programs.join(', ')}.`
  return { text: `Stored. Use it in Bash as $${stored.name}. You cannot read the value. Level: ${LEVEL_WORDS[stored.level]}.${only}${kept}`, stored }
}

/** Where the person allowed it: this folder, or all worktrees of the repo. */
export type Allowed = { ok: true; kind: Grant['kind'] } | { ok: false; text: string }

export async function allowHere($: $, name: string, who: Who, only?: Grant['kind']): Promise<Allowed> {
  const workspace = await currentWorkspace($)
  const r = await change($, omitUndefined({ op: 'allow' as const, name, by: who, workspace, only }), who)
  return r.ok ? { ok: true, kind: r.answer['kind'] === 'repo' ? 'repo' : 'path' } : r
}

/** Asks for each secret not usable here. Returns a refusal text, or undefined when all may run. */
export async function ensureGrants($: $, wanted: readonly Secret[], grants: readonly Grant[]): Promise<string | undefined> {
  const ws = await currentWorkspace($)
  for (const s of wanted) {
    if (isUsable(s, grants, ws)) continue
    const r = await allowHere($, s.name, 'agent')
    if (!r.ok) return `${denyGrant(s.name)} ${r.text}`
    // One note: the grant, then the secret's description and rules (the model knows the secret only by name until now).
    if (await reminder($, `${changeNote({ kind: 'granted', name: s.name })} ${secretState(s)}`)) markTold([s])
  }
  return undefined
}

export type RuleChange = { op: 'add'; kind: RuleKind; text: unknown } | { op: 'kind'; id: number; kind: RuleKind } | { op: 'rm'; id: number }
export type RuleChanged = { ok: true; delta: Delta } | { ok: false; text: string }

/** Adds, retypes or deletes one rule (D29). */
export async function changeRule($: $, s: Secret, c: RuleChange, who: Who): Promise<RuleChanged> {
  const { name } = s
  if (c.op === 'add') {
    const checked = checkRule(c.text)
    if ('error' in checked) return { ok: false, text: checked.error }
    if (s.rules.length >= RULES_MAX) return { ok: false, text: `this secret already has ${RULES_MAX} rules, the limit.` }
    const r = await change($, { op: 'rule_add', name, by: who, kind: c.kind, text: checked.text }, who)
    if (!r.ok) return r
    const id = typeof r.answer['id'] === 'number' ? r.answer['id'] : 0
    return { ok: true, delta: { kind: 'rule-added', name, id, rule: c.kind, text: checked.text } }
  }
  const rule = s.rules.find(r => r.id === c.id)
  if (rule === undefined) return { ok: false, text: `${name} has no rule ${c.id}. ${who === 'person' ? `See its rules with /secret rules ${name}.` : 'Call list_secrets for its rules.'}` }
  if (c.op === 'rm') {
    const r = await change($, { op: 'rule_remove', name, by: who, id: c.id }, who)
    return r.ok ? { ok: true, delta: { kind: 'rule-removed', name, id: c.id } } : r
  }
  if (rule.kind === c.kind) return { ok: false, text: `Rule ${c.id} of ${name} is already ${c.kind === 'ask' ? 'an ask' : 'a block'} rule.` }
  const r = await change($, { op: 'rule_kind', name, by: who, id: c.id, kind: c.kind }, who)
  return r.ok ? { ok: true, delta: { kind: 'rule-kind', name, id: c.id, rule: c.kind } } : r
}
