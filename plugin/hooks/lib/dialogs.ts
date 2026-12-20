import { DESCRIPTION_MAX } from './describe.js'
import type { Level } from './registry.js'
import { LEVEL_WORDS, RULE_TEXT_MAX, type RuleKind } from './rules.js'
import { asBlock, visible } from './visible.js'

/** A confirmation dialog for `$.ui.ask`. Every dialog lists the safe option first and never offers an "always" option (D25). */
export type Dialog = { question: string; options: string[] }
/** Who asks: the person typed the command (`/secret` from the composer), or Claude did (a tool call, or a command from elsewhere). */
export type Who = 'person' | 'agent'

/**
 * Every option of every question, in the words of `docs/questions.md`. The guide shows each of them: `languages.rs` compares the two, and
 * reads this list line by line.
 */
export const LABELS = {
  dontAdd: "Don't add",
  typeValue: 'Type the value',
  keepRules: 'Type the value, keep these rules',
  noRules: 'Type the value, without rules',
  levelOpen: 'No prompt',
  levelSession: 'Once per session',
  levelAlways: 'Always ask',
  keepLevel: 'Keep the level',
  changeLevel: 'Change the level',
  keepPrograms: 'Keep the programs as they are',
  anyProgram: 'Let any program use it',
  limitPrograms: 'Allow only the new list',
  keepDescription: 'Keep the description',
  newDescription: 'Use the new description',
  keepValue: 'Keep the value',
  newValue: 'Type a new value',
  keepAll: 'Keep all of it as it is',
  changeAll: 'Make all these changes',
  dontAddRule: "Don't add the rule",
  addRule: 'Add the rule',
  keepBlock: 'Keep it a block rule',
  keepAsk: 'Keep it an ask rule',
  makeBlock: 'Make it a block rule',
  makeAsk: 'Make it an ask rule',
  keepRule: 'Keep the rule',
  deleteRule: 'Delete the rule',
  keepSecret: 'Keep the secret',
  deleteSecret: 'Delete the secret and its value',
  dontAllow: "Don't allow",
  allowFolder: 'Allow in this folder',
  allowRepo: 'Allow in all worktrees of this repo',
  keepAllowed: 'Keep it allowed',
  stopAllowed: 'Stop allowing it here',
  keepRefused: 'Keep it refused',
  dontRun: "Don't run it",
  runOnce: 'Run it once',
} as const

/** Text that someone else wrote, shown in quotes: cut to the description maximum, with no quote inside it to end the quoting early, and nothing hidden (`visible`). A run of spaces is one space: a long one would push what follows to the start of a line, where it looks like a fact of the plugin's own. */
export function quoted(text: string, max = DESCRIPTION_MAX): string {
  const plain = text.replace(/["\u201c\u201d]/g, "'").replace(/ {2,}/g, ' ')
  // By characters, as the limits count: half a pair of units would be cut off a text that is within its limit.
  const chars = [...plain]
  return `"${visible(chars.slice(0, max).join(''))}${chars.length > max ? '…' : ''}"`
}

const path = (text: string): string => visible(text, 'path')

/** A rule's text is shown whole (its limit is above the description's): a cut rule would hide what the person approves. */
const quotedRule = (text: string, by: By | undefined): string => `${quoted(text, RULE_TEXT_MAX)}${by === 'agent' ? ' (from Claude)' : ''}`

/** Whose words a description is: text Claude wrote is marked, so it cannot pass for the plugin's own facts. */
export type By = 'agent' | 'person'
const written = (text: string, by: By | undefined): string => `${quoted(text)}${by === 'agent' ? ' (from Claude)' : ''}`

/** The whole question in the first line; Claude's are marked as its own. */
const title = (who: Who, text: string): string => (who === 'person' ? text : `Claude asks: ${text.charAt(0).toLowerCase()}${text.slice(1)}`)

/** A question as it is drawn: the question, then one labelled fact per line. */
const ask = (first: string, facts: readonly (readonly [label: string, text: string])[]): string =>
  facts.length === 0 ? first : `${first}\n\n${facts.map(([label, text]) => `${label}: ${text}`).join('\n')}`

export const programsText = (programs: readonly string[]): string => (programs.length === 0 ? 'any program' : programs.map(path).join(', '))

export const LEVEL_LABELS: Record<Level, string> = { open: LABELS.levelOpen, session: LABELS.levelSession, always: LABELS.levelAlways }
/** What each level asks of the person, in a few words. */
export const LEVEL_MEANS: Record<Level, string> = {
  open: 'commands run with no touch',
  session: 'one touch, then the secret stays open for the session',
  always: 'every command waits for your touch',
}
const levelText = (level: Level): string => `${LEVEL_WORDS[level]}: ${LEVEL_MEANS[level]}`

/** The levels of a new secret after the safe option: the plugin suggests once per session; a level Claude suggested goes before them, marked. */
const CREATE_ORDER: readonly Level[] = ['session', 'always', 'open']
const suggestedMark = (level: Level, claude: Level | undefined): string => (claude === level ? ' (Claude suggests)' : level === 'session' ? ' (suggested)' : '')

export type LevelDialog = Dialog & { levels: Map<string, Level> }

/** How a new secret is guarded. Every creation asks, whoever creates it; the dialog before it, or the person's own command, said what the secret is. `claude`: the level Claude suggested; it is shown first. */
export function levelDialog(i: { name: string; claude?: Level }): LevelDialog {
  const order = i.claude === undefined ? CREATE_ORDER : [i.claude, ...CREATE_ORDER.filter(l => l !== i.claude)]
  const levels = new Map(order.map(level => [`${LEVEL_LABELS[level]}${suggestedMark(level, i.claude)}`, level]))
  const facts = CREATE_ORDER.map(level => [LEVEL_LABELS[level], LEVEL_MEANS[level]] as const)
  return { question: ask(`When should ${i.name} ask for your touch?`, facts), options: [LABELS.dontAdd, ...levels.keys()], levels }
}

const effect = (k: RuleKind): string => (k === 'block' ? 'a command that breaks it is refused' : 'a command that breaks it stops for your OK')

/** `/secret run-once`: what refused the command, then the command last in a block of its own, as in the approval dialog. `command` is already fit to draw. `isComplete`: false when a script it may run was not read, so a change to it would go unnoticed. */
export function allowDialog(i: { rule?: { name: string; id: number; text: string; by?: By }; command: string; isComplete: boolean }): Dialog {
  const by = i.rule === undefined ? 'the check for an unrelated host' : `rule ${i.rule.id} of ${i.rule.name}: ${quotedRule(i.rule.text, i.rule.by)}`
  const facts: [string, string][] = [['Refused by', by], ['After', 'exactly this command may run one time, in the next 10 minutes']]
  if (!i.isComplete) facts.push(['Careful', 'a script it runs could not be read, so a change to that script would not be noticed'])
  return { question: `${ask('Let the refused command run once?', facts)}\n\n${asBlock(i.command)}`, options: [LABELS.keepRefused, LABELS.runOnce] }
}

export function ruleAddDialog(i: { name: string; kind: RuleKind; text: string; who: Who }): Dialog {
  return {
    question: ask(title(i.who, `Add ${i.kind === 'ask' ? 'an ask' : 'a block'} rule to ${i.name}?`), [['Rule', quotedRule(i.text, i.who)], ['After', effect(i.kind)]]),
    options: [LABELS.dontAddRule, LABELS.addRule],
  }
}

export function ruleKindDialog(i: { name: string; id: number; text: string; by?: By; from: RuleKind; to: RuleKind }): Dialog {
  const isAsk = i.to === 'ask'
  return {
    question: ask(`Make rule ${i.id} of ${i.name} ${isAsk ? 'an ask' : 'a block'} rule?`, [['Rule', quotedRule(i.text, i.by)], ['Now', effect(i.from)], ['After', effect(i.to)]]),
    options: isAsk ? [LABELS.keepBlock, LABELS.makeAsk] : [LABELS.keepAsk, LABELS.makeBlock],
  }
}

export function ruleRemoveDialog(i: { name: string; id: number; text: string; by?: By; kind: RuleKind }): Dialog {
  return {
    question: ask(`Delete rule ${i.id} of ${i.name}?`, [['Rule', quotedRule(i.text, i.by)], ['Now', effect(i.kind)], ['After', 'commands are no longer checked for it']]),
    options: [LABELS.keepRule, LABELS.deleteRule],
  }
}

/** What an edit changes: only what the person or Claude asked for, never a choice on top of it. */
export type Changes = {
  description?: { from: string; by?: By; to: string }
  value?: true
  programs?: { from: readonly string[]; to: readonly string[] }
  level?: { from: Level; to: Level }
}

const onlyWith = (programs: readonly string[]): string => (programs.length === 0 ? programsText(programs) : `only with ${programsText(programs)}`)

/** `level`: the secret's own, to say what still protects it when any program may use it. */
export function updateDialog(i: { name: string; who: Who; level: Level; changes: Changes }): Dialog {
  const { description, value, programs, level } = i.changes
  const parts: { first: string; what: string; now?: string; after: string; options: [string, string] }[] = []
  if (description !== undefined) {
    parts.push({ first: `Change the description of ${i.name}?`, what: 'description', now: written(description.from, description.by), after: written(description.to, i.who), options: [LABELS.keepDescription, LABELS.newDescription] })
  }
  if (value === true) parts.push({ first: `Type a new value for ${i.name}?`, what: 'value', after: 'the value stored now is gone', options: [LABELS.keepValue, LABELS.newValue] })
  if (programs !== undefined) {
    const isAny = programs.to.length === 0
    const still = isAny && level === undefined ? `. Level stays ${levelText(i.level)}` : ''
    parts.push({ first: isAny ? `Let any program use ${i.name}?` : `Allow ${i.name} only with ${programsText(programs.to)}?`, what: 'programs', now: onlyWith(programs.from), after: `${onlyWith(programs.to)}${still}`, options: [LABELS.keepPrograms, isAny ? LABELS.anyProgram : LABELS.limitPrograms] })
  }
  if (level !== undefined) parts.push({ first: `Change when ${i.name} asks for your touch?`, what: 'level', now: levelText(level.from), after: levelText(level.to), options: [LABELS.keepLevel, LABELS.changeLevel] })
  const one = parts[0]
  if (one !== undefined && parts.length === 1) return { question: ask(title(i.who, one.first), [...(one.now === undefined ? [] : [['Now', one.now] as const]), ['After', one.after]]), options: one.options }
  // Claude can ask for several at once: each has its own lines.
  const facts = parts.flatMap(p => [...(p.now === undefined ? [] : [[`Now, ${p.what}`, p.now] as const]), [`After, ${p.what}`, p.after] as const])
  return { question: ask(title(i.who, `Change the ${parts.map(p => p.what).join(', the ')} of ${i.name}?`), facts), options: [LABELS.keepAll, LABELS.changeAll] }
}

export function removeDialog(i: { name: string; description: string; by?: By; who: Who; rules?: number }): Dialog {
  const rules = i.rules ?? 0
  return {
    question: ask(title(i.who, `Delete ${i.name} and its value?`), [['What it is', written(i.description, i.by)], ['After', `the value cannot be recovered${rules === 0 ? '' : `, and its ${rules === 1 ? 'rule goes' : `${rules} rules go`} with it`}`]]),
    options: [LABELS.keepSecret, LABELS.deleteSecret],
  }
}

function grantScopes(only: 'path' | 'repo' | undefined, hasMain: boolean): string[] {
  if (only === 'path') return [LABELS.allowFolder]
  if (only === 'repo') return [LABELS.allowRepo]
  return hasMain ? [LABELS.allowFolder, LABELS.allowRepo] : [LABELS.allowFolder]
}

/** `only` limits the scope to the one the person chose in `/secret grant`; without it the repo option shows when the repo has a main root. The question names every place an option reaches. */
export function grantDialog(i: { name: string; description: string; home: string; root: string; main: string | null; who: Who; by?: By; only?: 'path' | 'repo' }): Dialog {
  const scopes = grantScopes(i.only, i.main !== null)
  const facts: [string, string][] = [['What it is', written(i.description, i.by)], ['Added in', path(i.home)]]
  if (scopes.includes(LABELS.allowFolder)) facts.push(['This folder', path(i.root)])
  if (scopes.includes(LABELS.allowRepo) && i.main !== null) facts.push(['This repo', `${path(i.main)} and all its worktrees`])
  const where = scopes.length > 1 ? 'here' : scopes[0] === LABELS.allowRepo ? 'in all worktrees of this repo' : 'in this folder'
  return { question: ask(title(i.who, `Allow ${i.name} ${where}?`), facts), options: [LABELS.dontAllow, ...scopes] }
}

/** `repo`: the main root of a repo-wide grant that goes with this revoke, which also covers the other worktrees. */
export function revokeDialog(i: { name: string; root: string; who: Who; repo?: string }): Dialog {
  const where = i.repo === undefined ? path(i.root) : `${path(i.root)} and every worktree of ${path(i.repo)}`
  return { question: ask(title(i.who, `Stop allowing ${i.name} here?`), [['Where', where], ['After', 'Claude can no longer use it there']]), options: [LABELS.keepAllowed, LABELS.stopAllowed] }
}
