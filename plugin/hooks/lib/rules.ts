// Per-secret usage rules (D27): their shape, and what Claude is told about a secret. How a command is judged is the helper's. Pure: no `$`.

import type { Level, Rule, Secret } from './registry.js'

export const RULES_MAX = 8
export const RULE_TEXT_MAX = 240

export type RuleKind = Rule['kind']
export const isKind = (v: unknown): v is RuleKind => v === 'block' || v === 'ask'

const asRecord = (v: unknown): Record<string, unknown> => (typeof v === 'object' && v !== null ? (v as Record<string, unknown>) : {})

export type Suggested = { kind: RuleKind; text: string }

/** The `rules` input of `request_secret`. What a rule may say, and how many there may be, is the helper's to check, before any window. */
export function suggestedOf(input: unknown): { rules: Suggested[] } | { error: string } {
  if (input === undefined) return { rules: [] }
  if (!Array.isArray(input)) return { error: 'rules must be a list of { kind, rule }.' }
  const rules: Suggested[] = []
  for (const [i, item] of input.entries()) {
    const { kind, rule } = asRecord(item)
    if (!isKind(kind)) return { error: `rules[${i + 1}]: kind must be "block" or "ask".` }
    if (typeof rule !== 'string') return { error: `rules[${i + 1}]: rule must be a string.` }
    rules.push({ kind, text: rule })
  }
  return { rules }
}

/** What the stale note compares: the description, every rule in order, the level and the program list. */
export const fingerprint = (s: Omit<Told, 'name'>): string => JSON.stringify([s.description, s.rules.map(r => [r.id, r.kind, r.text]), s.level, s.programs])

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
const ruleList = (s: { rules: readonly Rule[] }): string =>
  s.rules
    .map(r => `${r.id} (${r.kind}) "${r.text}"`)
    .join('; ')

/** What the model needs to know about one secret: its description and rules as they are now. */
function secretFacts(s: Told): string {
  const list = ruleList(s)
  const rules = list === '' ? 'no rules' : `rules: ${list}`
  const programs = s.programs.length === 0 ? '' : `; programs: ${s.programs.join(', ')}`
  return `${s.description}; level: ${LEVEL_WORDS[s.level]}${programs}; ${rules}. A command that breaks a block rule is refused: change it, do not work around it.`
}

export const secretState = (s: Told): string => `${s.name}: ${secretFacts(s)}`

/** A state the session was told before has changed. */
export const staleNote = (s: Told): string => `${s.name} changed: ${secretFacts(s)}`

/** A name the session was never told (after a plugin reload; the conversation may hold an old description): its state, not a claim that it changed. */
export const unseenNote = (s: Told): string => `${s.name} as it is now: ${secretFacts(s)}`

/** How to word a rule: a narrow rule that also names what is fine is judged better than a broad one. */
export const RULE_NARROW = 'Write a rule narrowly and name what is fine as well as what is not ("no plain SET or SET SESSION; SET LOCAL inside a transaction is fine"; "names of customers", not "name columns").'

export const RULES_GUIDE = `How a secret may be used goes in a rule, not in its description. A block rule refuses a command that breaks it; an ask rule stops the command for the person to approve. ${RULE_NARROW} Rules are for the person to loosen or remove; you can only propose one (add_rule).`
