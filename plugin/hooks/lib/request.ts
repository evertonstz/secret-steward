// What Claude asks for when it wants a new secret, as the box on the call's row and the dialog show it. Pure: no `$`.
import { type Dialog, KEEP_RULES, LEVEL_LABELS, NO_RULES, quoted } from './dialogs.js'
import type { Level } from './registry.js'
import { RULE_TEXT_MAX, type RuleKind, type Suggested } from './rules.js'
import { visible } from './visible.js'

export type Requested = { name: string; description: string; level?: Level; programs?: readonly string[]; rules?: readonly Suggested[] }

/** The request as the box draws it. Every text is one line with nothing hidden (`visible`), and whole. */
export type RequestView = { name: string; fields: { label: string; lines: string[] }[]; rules: { kind: RuleKind; text: string }[] }

export const REQUEST_TITLE = 'New secret'
export const REQUEST_AUTHOR = 'Everything below was written by Claude'
export const RULES_HINT = 'block: the command is refused · ask: it stops for your OK'

const LEVEL_MEANS: Record<Level, string> = { open: 'commands run with no touch', session: 'the first command waits for your touch', always: 'every command waits for your touch' }
const levelLine = (level: Level): string => `${LEVEL_LABELS[level]}: ${LEVEL_MEANS[level]}`

const programLines = (programs: readonly string[] | undefined): string[] => (programs === undefined || programs.length === 0 ? ['any program'] : programs.map(p => visible(p, 'path')))

export function requestView(r: Requested): RequestView {
  return {
    name: r.name,
    fields: [
      { label: 'What it is', lines: [visible(r.description)] },
      ...(r.level === undefined ? [] : [{ label: 'Guard', lines: [levelLine(r.level)] }]),
      { label: 'Only with', lines: programLines(r.programs) },
    ],
    rules: (r.rules ?? []).map(x => ({ kind: x.kind, text: visible(x.text) })),
  }
}

const VALUE_NOW = 'Type its value now?'

/**
 * The request whole, for a dialog with no box above it: a line for each field and a paragraph for each rule. What Claude wrote is in
 * quotes and cannot hold a line break, so it cannot pass for a line of the plugin's own.
 */
export function requestDialog(r: Requested): Dialog {
  const rules = r.rules ?? []
  const facts = [
    `What it is: ${quoted(r.description)}`,
    ...(r.level === undefined ? [] : [`Guard: ${levelLine(r.level)}`]),
    `Only with: ${programLines(r.programs).join(', ')}`,
  ].join('\n')
  const listed = rules.map((x, n) => `${n + 1}. ${x.kind}: ${quoted(x.text, RULE_TEXT_MAX)}`)
  return {
    question: [`Claude asks for a new secret: ${r.name}`, facts, ...(rules.length === 0 ? [] : [`Rules (${RULES_HINT}):`, ...listed]), `Claude wrote all of this. ${VALUE_NOW}`].join('\n\n'),
    options: rules.length === 0 ? ["Don't add", 'Type the value'] : ["Don't add", KEEP_RULES, NO_RULES],
  }
}

const count = (n: number, what: string): string => `${n} ${what}${n === 1 ? '' : 's'}`

/** The question under the box. It names the secret and counts the rules, so the person can tell which box it belongs to. */
export function underBox(r: Requested): string {
  const rules = r.rules ?? []
  const blocks = rules.filter(x => x.kind === 'block').length
  const programs = r.programs?.length ?? 0
  const has = [programs === 0 ? 'any program' : count(programs, 'program'), rules.length === 0 ? 'no rules' : `${count(rules.length, 'rule')} (${blocks} block, ${rules.length - blocks} ask)`]
  return `Add ${r.name}? Claude's request is in the box above: ${has.join(', ')}. ${VALUE_NOW}`
}
