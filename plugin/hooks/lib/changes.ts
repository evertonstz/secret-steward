import { type Level } from './registry.js'
import { LEVEL_WORDS, type RuleKind } from './rules.js'

export const LIST_HINT = 'Call list_secrets for the full list.'

/** One change to a secret or a grant (D25, D7): what the model is told after it, and nothing else. */
export type Delta =
  | { kind: 'added'; name: string; description: string }
  | { kind: 'updated'; name: string; description: boolean; value: boolean; level?: Level; programs?: readonly string[] }
  | { kind: 'removed'; name: string }
  | { kind: 'granted'; name: string }
  | { kind: 'revoked'; name: string }
  | { kind: 'rule-added'; name: string; id: number; rule: RuleKind; text: string }
  | { kind: 'rule-kind'; name: string; id: number; rule: RuleKind }
  | { kind: 'rule-removed'; name: string; id: number }

function updatedParts(d: { description: boolean; value: boolean; level?: Level; programs?: readonly string[] }): string {
  const parts: string[] = []
  if (d.description) parts.push('description')
  if (d.value) parts.push('value')
  if (d.level !== undefined) parts.push(`level: ${LEVEL_WORDS[d.level]}`)
  if (d.programs !== undefined) parts.push(`programs: ${d.programs.length === 0 ? 'any' : d.programs.join(', ')}`)
  return parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : (parts[0] ?? 'nothing')
}

function core(d: Delta): string {
  switch (d.kind) {
    case 'added':
      return `added $${d.name}: ${d.description}`
    case 'updated':
      return `updated ${d.name} (${updatedParts(d)})`
    case 'removed':
      return `removed ${d.name}`
    case 'granted':
      return `${d.name} is now usable here`
    case 'revoked':
      return `${d.name} is no longer usable here unless it was added here`
    case 'rule-added':
      return `added ${d.rule} rule ${d.id} to ${d.name}: ${d.text}`
    case 'rule-kind':
      return `rule ${d.id} of ${d.name} is now ${d.rule === 'ask' ? 'an ask' : 'a block'} rule`
    case 'rule-removed':
      return `removed rule ${d.id} of ${d.name}`
  }
}

/** The note for one change: the delta, then the pointer to the full list. Never a value. */
export function changeNote(d: Delta): string {
  const text = core(d)
  return `${text}${text.endsWith('.') ? '' : '.'} ${LIST_HINT}`
}
