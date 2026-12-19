import { quoted } from './dialogs.js'
import type { Digest } from './digest.js'
import { abbreviation, type Briefed, type Cut, RULE_TEXT_MAX, type RuleKind, secretBrief } from './rules.js'
import { asBlock, visible } from './visible.js'

// The AskUserQuestion tree may use 12 rows on the terminal, counted at 40 columns whatever the real width; the border takes two
// rows and, with its padding, four columns, so a Text counts at 36. Measured with the test kit: the largest card is refused at 40.
export const CARD_ROWS = 10
const ROW_WIDTH = 36
const LABEL_WIDTH = 7
// A heading longer than two rows is cut; its full text goes to `rest`.
const HEADING_MAX = 72
const MORE_CAUSES_AT = 3

export const ASK_QUESTION = 'Run this command?'
export const SUMMARY_CAUTION = 'Summary by a model, may be wrong'

/** `rule`: a rule's own words in the box: the label red, the text in the normal colour. */
export type Tone = 'danger' | 'warn' | 'plain' | 'dim' | 'rule'
/** `bold` marks a heading. A labelled row is one Text: the label padded to `LABEL_WIDTH`, then the text. */
export type CardRow = { label?: string; text: string; tone: Tone; bold?: true }
/** `rest`: the lines the card had to cut, for the question under the card. */
export type Card = { rows: CardRow[]; rest: string[] }

export const padLabel = (label: string): string => label.padEnd(LABEL_WIDTH)

const unitWidth = (code: number): number => (code < 0x80 ? 1 : 2)

/** Columns a text takes: every UTF-16 unit outside ASCII counts 2, which is never less than what the engine counts (wide characters take 2, a pair of units takes 2 or 1). */
export const widthOf = (text: string): number => {
  let n = 0
  for (let i = 0; i < text.length; i++) n += unitWidth(text.charCodeAt(i))
  return n
}

/** The longest start of `text` that takes at most `max` columns, on whole characters (a surrogate pair is never split). */
export function cutWidth(text: string, max: number): string {
  let n = 0
  let out = ''
  for (const ch of text) {
    const w = widthOf(ch)
    if (n + w > max) break
    n += w
    out += ch
  }
  return out
}

const rowLength = (r: CardRow): number => (r.label === undefined ? 0 : LABEL_WIDTH) + widthOf(visible(r.text))

/** An upper bound of the rows the engine counts for a tree of these Texts. */
export const countRows = (rows: readonly CardRow[]): number => rows.reduce((n, r) => n + Math.max(1, Math.ceil(rowLength(r) / ROW_WIDTH)), 0)

/** `unclear`: the judges could not tell whether the command breaks it (it asks, but "may break" would claim too much). */
export type CardRule = { name: string; id: number; kind: RuleKind; text: string; by?: 'agent' | 'person'; unclear?: true }

export type CardView = {
  names: readonly string[]
  leak?: { why?: string }
  rules: readonly CardRule[]
  keychain: boolean
  couldNot?: 'leak' | 'rules' | 'both'
  digest?: Digest
  /** Characters of the command the question leaves out. */
  hidden?: number
}

const COULD_NOT = { leak: 'Could not check for a leak', rules: 'Could not check the rules', both: 'Could not check this command' } as const
const KEYCHAIN_HEADING = 'Reads the secret store directly'
const exposes = (v: CardView): string => `May expose ${v.names.join(', ')}`
const longCommand = (hidden: number): string => `Long command: ${hidden} characters not shown`

/** The rules that may be broken, then the ones that could not be checked; each group keeps its order. */
const ordered = (rules: readonly CardRule[]): CardRule[] => [...rules.filter(r => r.unclear !== true), ...rules.filter(r => r.unclear === true)]

function headings(v: CardView): string[] {
  const out = ordered(v.rules).map(r => `${r.unclear === true ? 'Could not check' : 'May break'} ${r.kind === 'block' ? 'block ' : ''}rule ${r.id} of ${r.name}${r.kind === 'ask' ? ' (needs your OK)' : ''}`)
  if (v.leak !== undefined) out.push(exposes(v))
  if (v.keychain) out.push(KEYCHAIN_HEADING)
  if (v.couldNot !== undefined) out.push(COULD_NOT[v.couldNot])
  return out
}

const ellipsis = (text: string, max: number): string => (widthOf(text) > max ? `${cutWidth(text, max - 2)}…` : text)

const FROM_CLAUDE = ' (from Claude)'
// The rule as a person must read it: quoted, on one line, marked when Claude wrote it.
const ruleText = (r: CardRule): string => `${quoted(r.text, RULE_TEXT_MAX)}${r.by === 'agent' ? FROM_CLAUDE : ''}`
const ruleInFull = (r: CardRule): string => `Rule ${r.id} of ${r.name} in full: ${ruleText(r)}`

/** What stays in the card at one step of fitting it. `fit`: the first rule's text is cut to what the rows allow. */
type Keep = { does: boolean; why: boolean; risk: boolean; fit: boolean }

// Cut in this order until the card fits. A heading and the long-command row are never dropped.
const STEPS: readonly Keep[] = [
  { does: true, why: true, risk: true, fit: false },
  { does: false, why: true, risk: true, fit: false },
  { does: false, why: true, risk: true, fit: true },
  { does: false, why: false, risk: true, fit: true },
  { does: false, why: false, risk: false, fit: true },
]

function build(v: CardView, keep: Keep): Card {
  const rest: string[] = []
  const all = headings(v)
  const many = all.length > MORE_CAUSES_AT
  const shown = many ? all.slice(0, MORE_CAUSES_AT - 1) : all
  const top: CardRow[] = shown.map(h => ({ text: ellipsis(h, HEADING_MAX), tone: 'danger', bold: true }))
  if (many) {
    top.push({ text: `and ${all.length - shown.length} more`, tone: 'danger', bold: true })
    rest.push(...all)
  } else {
    rest.push(...shown.filter(h => widthOf(h) > HEADING_MAX))
  }

  const bottom: CardRow[] = []
  const why = visible(v.leak?.why ?? '')
  if (why !== '' && keep.why) bottom.push({ text: why, tone: 'plain' })
  if (v.hidden !== undefined && v.hidden > 0) bottom.push({ text: longCommand(v.hidden), tone: 'danger' })
  const d = v.digest === undefined ? undefined : { does: visible(v.digest.does), risk: visible(v.digest.risk) }
  if (d !== undefined && (keep.does || keep.risk)) bottom.push({ text: SUMMARY_CAUTION, tone: 'dim' })
  if (d !== undefined && keep.does) bottom.push({ label: 'Does', text: d.does, tone: 'plain' })
  if (d !== undefined && keep.risk) bottom.push({ label: 'Risk', text: d.risk, tone: 'warn' })

  const rules = ordered(v.rules)
  const first = rules[0]
  const middle: CardRow[] = []
  if (first !== undefined) {
    const full = ruleText(first)
    const room = keep.fit ? Math.max(1, CARD_ROWS - countRows([...top, ...bottom])) * ROW_WIDTH : Number.POSITIVE_INFINITY
    if (widthOf(full) <= room) {
      middle.push({ text: full, tone: 'plain' })
    } else {
      // Two quotes and the ellipsis (2 columns) take 4.
      const inner = quoted(first.text, RULE_TEXT_MAX).slice(1, -1)
      middle.push({ text: `"${cutWidth(inner, room - 4)}…"`, tone: 'plain' })
      rest.push(ruleInFull(first))
    }
  }
  for (const r of rules.slice(1)) rest.push(ruleInFull(r))
  if (why !== '' && !keep.why) rest.push(`Why: ${why}`)
  if (d !== undefined && !keep.does) rest.push(`Does: ${d.does}`)
  if (d !== undefined && !keep.risk) rest.push(`Risk: ${d.risk}`)
  return { rows: [...top, ...middle, ...bottom], rest }
}

/** The card for one flagged command, at most `CARD_ROWS` rows. What it cuts is whole in `rest`. */
export function cardFor(v: CardView): Card {
  let card = build(v, STEPS[0]!)
  for (const keep of STEPS.slice(1)) {
    if (countRows(card.rows) <= CARD_ROWS) break
    card = build(v, keep)
  }
  return card
}

/**
 * Every cause of the flagged command, whole, for the box on the command's own row: it has no row limit, so nothing is cut or
 * moved to the question. Every text is one line (`visible`); a rule is its own words, with no quotes and no mark of who wrote it.
 */
export function boxRows(v: CardView): CardRow[] {
  const rows: CardRow[] = []
  const several = new Set(v.rules.map(r => r.name)).size > 1
  for (const [heading, group] of [['May break', v.rules.filter(r => r.unclear !== true)], ['Could not check', v.rules.filter(r => r.unclear === true)]] as const) {
    if (group.length === 0) continue
    rows.push({ text: `${heading} ${group.length} rule${group.length === 1 ? '' : 's'}`, tone: 'danger', bold: true })
    for (const r of group) rows.push({ label: `${r.kind === 'block' ? 'Block rule' : 'Rule'} ${r.id}${several ? ` of ${r.name}` : ''}`, text: visible(r.text), tone: 'rule' })
  }
  if (v.leak !== undefined) {
    rows.push({ text: exposes(v), tone: 'danger', bold: true })
    const why = visible(v.leak.why ?? '')
    if (why !== '') rows.push({ label: 'Why', text: why, tone: 'plain' })
  }
  if (v.keychain) rows.push({ text: KEYCHAIN_HEADING, tone: 'danger', bold: true })
  if (v.couldNot !== undefined) rows.push({ text: COULD_NOT[v.couldNot], tone: 'danger', bold: true })
  if (v.hidden !== undefined && v.hidden > 0) rows.push({ text: longCommand(v.hidden), tone: 'danger' })
  if (v.digest !== undefined) {
    rows.push({ label: 'Does', text: visible(v.digest.does), tone: 'plain' }, { label: 'Risk', text: visible(v.digest.risk), tone: 'warn' }, { text: SUMMARY_CAUTION, tone: 'dim' })
  }
  return rows
}

/** A box label as drawn: up to 6 characters pad to 8 columns, a longer one gets two spaces. */
export const boxLabel = (label: string): string => (label.length <= 6 ? label.padEnd(8) : `${label}  `)

export const fullQuestion = (reason: string, shown: string): string => `${reason}\n\n${asBlock(shown)}\n\n${ASK_QUESTION}`

/** The question line, what the card cut, then the command last: only `| ` lines follow the plugin's own rows. */
export const shortQuestion = (shown: string, rest: readonly string[]): string => [ASK_QUESTION, '', ...(rest.length === 0 ? [] : [...rest, '']), asBlock(shown)].join('\n')

/** First line of the question when the box is drawn on the command's row. */
export const BOX_QUESTION = 'Run this command? The red box above says why.'

/** The question under the box: nothing the box says is repeated, and the command comes last behind `| `. */
export const boxQuestion = (shown: string): string => `${BOX_QUESTION}\n\n${asBlock(shown)}`

// The rows a dialog may use on the other surfaces (48), less the frame and some room.
const WIDE_ROWS = 40

/**
 * True when the command surely fits whole into the dialog's tree, with a frame. Measured with the test kit: the engine counts the
 * lines of a `Code` and a row for every 40 columns of the whole text, not of each line.
 */
export const fitsDialog = (shown: string, surface: string): boolean =>
  shown.split('\n').length + Math.ceil(widthOf(shown) / 40) <= (surface === 'terminal' ? CARD_ROWS : WIDE_ROWS)

// Whole up to 1500 characters and 24 lines; the end of a command matters most, so a cut keeps a third of it.
const COMMAND_CUT: Cut = { max: 1500, head: 1000, tail: 500, lines: 24 }

export const commandView = (command: string): { shown: string; hidden: number } => {
  const { text, hidden } = abbreviation(command, COMMAND_CUT)
  return { shown: text, hidden }
}

/**
 * The person's typed words on one line, for the agent. Hiding characters go instead of being shown by their number: these words are
 * masked again afterwards, and a number in the middle of a value would keep it from being found.
 */
export const cleanWords = (text: string): string =>
  text
    .replace(/[\t\n\r\v\f]/g, ' ')
    .replace(/[\p{Cc}\p{Cf}]/gu, '')
    .replace(/\s+/g, ' ')
    .trim()

export const WORDS_MAX = 500

export type Said = { words: string } | 'lost'

/** The refusal the agent reads when the person did not approve (D31). `causes` is the ask reason without its prefix and without the digest. */
export function deniedReason(i: { causes: string; said?: Said; secrets: readonly Briefed[] }): string {
  let said = ''
  if (i.said === 'lost') said = ' They typed an answer that could not be passed on; ask them.'
  else if (i.said !== undefined) said = ` They said: ${quoted(i.said.words, WORDS_MAX)}.`
  // Each named secret's description beside its rules (D33), also one with no rules.
  const rules = i.secrets.map(s => ` ${secretBrief(s)}`).join('')
  return `secret-steward: the person did not approve this command, so it did not run.${said} Why it was flagged: ${i.causes}${rules} Do not run it again or do the same thing another way. Continue with the rest of the task; if you need this command, change it to follow the rules or ask the person.`
}
