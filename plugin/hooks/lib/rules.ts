// Per-secret usage rules (D27): their shape, and what Claude is told about a secret. How a command is judged is the helper's. Pure: no `$`.

import { lineProblem, SECRET_SHAPES } from './describe.js'
import type { Level, Rule, Secret } from './registry.js'

export const RULES_MAX = 8
export const RULE_TEXT_MAX = 240

export type RuleKind = Rule['kind']
export const isKind = (v: unknown): v is RuleKind => v === 'block' || v === 'ask'

const asRecord = (v: unknown): Record<string, unknown> => (typeof v === 'object' && v !== null ? (v as Record<string, unknown>) : {})

// ---- shape of a rule ----

export type Checked = { text: string } | { error: string }

/** One line, 1 to 240 characters, and nothing that looks like a secret value (same shapes as a description). */
export function checkRule(input: unknown): Checked {
  if (typeof input !== 'string') return { error: 'a rule must be a string.' }
  const text = input.trim()
  if (text === '') return { error: 'a rule needs text: say what must not happen, or what needs the person.' }
  const problem = lineProblem('a rule', text, RULE_TEXT_MAX)
  if (problem !== undefined) return { error: problem }
  if (SECRET_SHAPES.some(shape => shape.test(text))) return { error: 'a rule looks like it contains a secret value, or has a word of 32 or more unbroken characters (a long URL path or setting name does). Leave any value out; shorten or split a long word.' }
  return { text }
}

export type Suggested = { kind: RuleKind; text: string }

/** The `rules` input of `request_secret`: at most 8, each checked. One bad rule refuses the whole list, with the reason. */
export function checkSuggested(input: unknown): { rules: Suggested[] } | { error: string } {
  if (input === undefined) return { rules: [] }
  if (!Array.isArray(input)) return { error: 'rules must be a list of { kind, rule }.' }
  if (input.length > RULES_MAX) return { error: `rules has ${input.length} entries; the limit is ${RULES_MAX}.` }
  const rules: Suggested[] = []
  for (const [i, item] of input.entries()) {
    const { kind, rule } = asRecord(item)
    if (!isKind(kind)) return { error: `rules[${i + 1}]: kind must be "block" or "ask".` }
    const checked = checkRule(rule)
    if ('error' in checked) return { error: `rules[${i + 1}]: ${checked.error}` }
    rules.push({ kind, text: checked.text })
  }
  return { rules }
}

/** What the stale note compares: the description, every rule in order, the level and the program list. */
export const fingerprint = (s: { description: string; rules: readonly Rule[]; level?: string; programs?: readonly string[] }): string =>
  JSON.stringify([s.description, s.rules.map(r => [r.id, r.kind, r.text]), s.level ?? null, s.programs ?? []])

// ---- texts ----

/** How a secret is guarded, in words (D35). */
export const LEVEL_WORDS = { open: 'no prompt', session: 'once per session', always: 'always ask' } as const

/** What each level asks of the person, in a few words. */
export const LEVEL_MEANS: Record<Level, string> = {
  open: 'commands run with no touch',
  session: 'one touch, then the secret stays open for the session',
  always: 'every command waits for your touch',
}

/** One line per rule, indented, for a list. */
export const ruleLines = (s: { rules: readonly Rule[] }, indent = '  '): string[] => s.rules.map(r => `${indent}rule ${r.id} (${r.kind}): ${r.text}`)

type Told = Pick<Secret, 'name' | 'description' | 'rules' | 'level' | 'programs'>

/** The rules of a secret as `1 (block) "text"; 2 (ask) "text"`, empty with no rules. */
export const ruleList = (s: { rules: readonly Rule[] }): string =>
  s.rules
    .map(r => `${r.id} (${r.kind}) "${r.text}"`)
    .join('; ')

/** What the model needs to know about one secret: its description and rules as they are now. */
function secretFacts(s: Told): string {
  const list = ruleList(s)
  const rules = list === '' ? 'no rules' : `rules: ${list}`
  const level = s.level === undefined ? '' : `; level: ${LEVEL_WORDS[s.level]}`
  const programs = s.programs === undefined || s.programs.length === 0 ? '' : `; programs: ${s.programs.join(', ')}`
  return `${s.description}${level}${programs}; ${rules}. A command that breaks a block rule is refused: change it, do not work around it.`
}

export const secretState = (s: Told): string => `${s.name}: ${secretFacts(s)}`

/** A state the session was told before has changed. */
export const staleNote = (s: Told): string => `${s.name} changed: ${secretFacts(s)}`

/** A name the session was never told (after a plugin reload; the conversation may hold an old description): its state, not a claim that it changed. */
export const unseenNote = (s: Told): string => `${s.name} as it is now: ${secretFacts(s)}`

/** How to word a rule: a narrow rule that also names what is fine is judged better than a broad one. */
export const RULE_NARROW = 'Write a rule narrowly and name what is fine as well as what is not ("no plain SET or SET SESSION; SET LOCAL inside a transaction is fine"; "names of customers", not "name columns").'

export const RULES_GUIDE = `How a secret may be used goes in a rule, not in its description. A block rule refuses a command that breaks it; an ask rule stops the command for the person to approve. ${RULE_NARROW} Rules are for the person to loosen or remove; you can only propose one (add_rule).`
