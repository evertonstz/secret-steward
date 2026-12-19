import { DESCRIPTION_MAX } from './describe.js'
import { type Level, LEVELS, stricter } from './registry.js'
import { LEVEL_WORDS, RULE_TEXT_MAX, type RuleKind, type Suggested } from './rules.js'
import { asBlock, visible } from './visible.js'

/** A confirmation dialog for `$.ui.ask`. Every dialog lists the safe option first and never offers an "always" option (D25). */
export type Dialog = { question: string; options: string[] }
/** Who asks: the person typed the command (`/secret` from the composer), or Claude did (a tool call, or a command from elsewhere). */
export type Who = 'person' | 'agent'

export const GRANT_FOLDER = 'Allow in this folder'
export const GRANT_REPO = 'Allow in all worktrees of this repo'
export const DENY_GRANT = "Don't allow"

const asks = (who: Who): string => (who === 'person' ? 'You asked to' : 'Claude asks to')

/** Text that someone else wrote, shown in quotes: cut to the description maximum, with no quote inside it to end the quoting early, and nothing hidden (`visible`). */
export function quoted(text: string, max = DESCRIPTION_MAX): string {
  const plain = text.replace(/["\u201c\u201d]/g, "'")
  // By characters, as the limits count: half a pair of units would be cut off a text that is within its limit.
  const chars = [...plain]
  return `"${visible(chars.slice(0, max).join(''))}${chars.length > max ? '…' : ''}"`
}

const path = (text: string): string => visible(text, 'path')

/** A rule's text is shown whole (its limit is above the description's): a cut rule would hide what the person approves. */
const quotedRule = (text: string): string => quoted(text, RULE_TEXT_MAX)

/** Whose words a description is: text Claude wrote is marked, so it cannot pass for the plugin's own facts. */
export type By = 'agent' | 'person'
const written = (text: string, by: By | undefined): string => `${quoted(text)}${by === 'agent' ? ' (from Claude)' : ''}`

export const KEEP_RULES = 'Type the value, keep these rules'
export const NO_RULES = 'Type the value, without rules'

const programsText = (programs: readonly string[]): string => (programs.length === 0 ? 'any program' : programs.map(path).join(', '))

/** Claude asks for a new secret; the description is Claude's own text. */
export function requestDialog(i: { name: string; description: string; rules?: readonly Suggested[]; programs?: readonly string[] }): Dialog {
  const rules = i.rules ?? []
  const programs = i.programs === undefined || i.programs.length === 0 ? '' : ` It could be used only with ${programsText(i.programs)} (from Claude).`
  if (rules.length === 0) {
    return {
      question: `Claude asks for a new secret ${i.name}: ${quoted(i.description)} (from Claude).${programs} Type its value now?`,
      options: ["Don't add", 'Type the value'],
    }
  }
  const listed = rules.map((r, n) => `${n + 1}. ${r.kind}: ${quotedRule(r.text)} (from Claude)`).join(' ')
  return {
    question: `Claude asks for a new secret ${i.name}: ${quoted(i.description)} (from Claude), with ${rules.length === 1 ? 'this rule' : 'these rules'} for using it. ${listed}${programs} Type its value now?`,
    options: ["Don't add", KEEP_RULES, NO_RULES],
  }
}

export const LEVEL_LABELS: Record<Level, string> = { open: 'No prompt', session: 'Once per session', always: 'Always ask' }
const LEVEL_EXPLAINED =
  'Once per session: the first command that uses it waits for your touch, later ones in this session do not. Always ask: every command that uses it waits for your touch. No prompt: commands run with no touch.'

/** The levels of a new secret after the safe option: the plugin suggests once per session; a level Claude suggested goes before them, marked. */
const CREATE_ORDER: readonly Level[] = ['session', 'always', 'open']
const suggestedMark = (level: Level, claude: Level | undefined): string => (claude === level ? ' (Claude suggests)' : level === 'session' ? ' (suggested)' : '')

export type LevelDialog = Dialog & { levels: Map<string, Level> }

/** How a new secret is guarded. Every creation asks, whoever creates it. `claude`: the level Claude suggested; it is shown first. */
export function levelDialog(i: { name: string; description: string; by: Who; claude?: Level }): LevelDialog {
  const order = i.claude === undefined ? CREATE_ORDER : [i.claude, ...CREATE_ORDER.filter(l => l !== i.claude)]
  const levels = new Map<string, Level>()
  const options = ["Don't add"]
  for (const level of order) {
    const label = `${LEVEL_LABELS[level]}${suggestedMark(level, i.claude)}`
    levels.set(label, level)
    options.push(label)
  }
  return { question: `How should ${i.name} (${written(i.description, i.by)}) be guarded? ${LEVEL_EXPLAINED}`, options, levels }
}

const rulesGo = (n: number): string => (n === 0 ? '' : ` Its ${n === 1 ? 'rule goes' : `${n} rules go`} with it.`)

const effect = (k: RuleKind): string => (k === 'block' ? 'a command that breaks it is refused' : 'a command that breaks it stops for your approval')

/** `/secret allow`: what refused the command, then the command last in a block of its own, as in the approval dialog. `command` is already fit to draw. `isComplete`: false when a script it may run was not read, so a change to it would go unnoticed. */
export function allowDialog(i: { rule?: { name: string; id: number; text: string }; command: string; isComplete: boolean }): Dialog {
  const why = i.rule === undefined ? 'the check for an unrelated host' : `rule ${i.rule.id} of ${i.rule.name}: ${quotedRule(i.rule.text)}`
  return {
    question: `You asked to let a refused command run once, exactly as written, for 10 minutes. It was refused by ${why}.${i.isComplete ? '' : ' A script it runs could not be read: a change to that script would not be noticed.'} Go ahead?\n\n${asBlock(i.command)}`,
    options: ['Keep it refused', 'Run it once'],
  }
}

export function ruleAddDialog(i: { name: string; kind: RuleKind; text: string; who: Who }): Dialog {
  return {
    question: `${asks(i.who)} add a ${i.kind} rule to ${i.name}: ${quotedRule(i.text)}${i.who === 'agent' ? ' (from Claude)' : ''}. With it, ${effect(i.kind)}. Go ahead?`,
    options: ["Don't add the rule", `Add the ${i.kind} rule`],
  }
}

export function ruleKindDialog(i: { name: string; id: number; text: string; from: RuleKind; to: RuleKind }): Dialog {
  return {
    question: `You asked to change rule ${i.id} of ${i.name} (${quotedRule(i.text)}) from ${i.from} to ${i.to}: ${effect(i.to)}. Go ahead?`,
    options: [`Keep it ${i.from}`, `Make it ${i.to}`],
  }
}

export function ruleRemoveDialog(i: { name: string; id: number; text: string; kind: RuleKind }): Dialog {
  return {
    question: `You asked to delete the ${i.kind} rule ${i.id} of ${i.name}: ${quotedRule(i.text)}. Commands that break it are no longer checked. Go ahead?`,
    options: [`Keep rule ${i.id}`, `Delete rule ${i.id}`],
  }
}

/** What an edit does to the level: `to` is the new one when it is part of the change, `offer` adds the choice of keeping or changing it to the dialog. */
export type LevelChange = { current: Level; to?: Level; offer: boolean }
export type UpdateDialog = Dialog & { levels: Map<string, Level> }

const keepLabel = (i: { name: string }): string => `Keep ${i.name} as is`

/** The levels a dialog may offer as a choice: Claude only the same or stricter ones (D44), the person any. */
function offered(l: LevelChange, who: Who): Level[] {
  const others = LEVELS.filter(x => x !== l.current && x !== l.to)
  return who === 'agent' ? others.filter(x => stricter(x, l.current) === x) : others
}

export function updateDialog(i: { name: string; home: string; oldDescription: string; oldBy?: By; newDescription?: string; newValue: boolean; who: Who; programs?: { from: readonly string[]; to: readonly string[] }; level?: LevelChange }): UpdateDialog {
  const parts: string[] = []
  if (i.newDescription !== undefined) parts.push(`description ${written(i.oldDescription, i.oldBy)} -> ${written(i.newDescription, i.who)}`)
  if (i.newValue) parts.push('the value will be replaced, you type the new one')
  if (i.programs !== undefined) parts.push(`programs ${programsText(i.programs.from)} -> ${programsText(i.programs.to)}`)
  const l = i.level
  if (l?.to !== undefined) parts.push(`level ${LEVEL_WORDS[l.current]} -> ${LEVEL_WORDS[l.to]}${l.offer && i.who === 'agent' ? ' (from Claude)' : ''}`)
  const levels = new Map<string, Level>()
  const options = [keepLabel(i)]
  if (l?.offer !== true) {
    options.push(`Change ${i.name}`)
  } else {
    // The change, once for each level the person may pick; the one Claude proposed comes first.
    const choices = [...(l.to === undefined ? [] : [l.to]), l.current, ...offered(l, i.who)]
    for (const level of choices) {
      const label = level === l.current ? `Change ${i.name}, keep level ${LEVEL_WORDS[level]}` : `Change ${i.name}, level ${LEVEL_WORDS[level]}${level === l.to && i.who === 'agent' ? ' (Claude proposes)' : ''}`
      options.push(label)
      levels.set(label, level)
    }
    parts.push(`the level is ${LEVEL_WORDS[l.current]}: keep it or change it`)
  }
  return { question: `${asks(i.who)} change ${i.name} (home ${path(i.home)}): ${parts.join('; ')}. Go ahead?`, options, levels }
}

export function removeDialog(i: { name: string; description: string; by?: By; who: Who; rules?: number }): Dialog {
  return {
    question: `${asks(i.who)} delete ${i.name} (${written(i.description, i.by)}). Its value is deleted from the helper's store and cannot be recovered.${rulesGo(i.rules ?? 0)} Go ahead?`,
    options: [`Keep ${i.name}`, `Delete ${i.name}`],
  }
}

function grantScopes(only: 'path' | 'repo' | undefined, hasMain: boolean): string[] {
  if (only === 'path') return [GRANT_FOLDER]
  if (only === 'repo') return [GRANT_REPO]
  return hasMain ? [GRANT_FOLDER, GRANT_REPO] : [GRANT_FOLDER]
}

/** `only` limits the scope to the one the person chose in `/secret grant`; without it the repo option shows when the repo has a main root. */
export function grantDialog(i: { name: string; description: string; home: string; root: string; hasMain: boolean; who: Who; by?: By; only?: 'path' | 'repo' }): Dialog {
  return {
    question: `${asks(i.who)} use ${i.name} (${written(i.description, i.by)}, added in ${path(i.home)}) in ${path(i.root)}. Go ahead?`,
    options: [DENY_GRANT, ...grantScopes(i.only, i.hasMain)],
  }
}

/** `repo`: the main root of a repo-wide grant that goes with this revoke, which also covers the other worktrees. */
export function revokeDialog(i: { name: string; root: string; who: Who; repo?: string }): Dialog {
  const scope = i.repo === undefined ? path(i.root) : `${path(i.root)} and every worktree of ${path(i.repo)}`
  return { question: `${asks(i.who)} stop ${i.name} being usable in ${scope}. Go ahead?`, options: ['Keep it usable', `Revoke ${i.name} here`] }
}
