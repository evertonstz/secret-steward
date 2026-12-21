// The answer of `/secret list`: its text, and how that text is coloured. The colours are read back from the text, because
// the transcript keeps only the text: a resumed session draws its old lists the same way. Pure: no `$`.

import { type Grant, grantReaches, pathCovers, type Secret, usable, type Workspace } from './registry.js'
import { LEVEL_WORDS, ruleLines } from './rules.js'

export function listText(l: { secrets: readonly Secret[]; grants: readonly Grant[] }, ws: Workspace): string {
  const here = usable(l.secrets, l.grants, ws)
  const lines = [`Workspace: ${ws.root}${ws.mainRoot === null ? '' : ` (repo ${ws.mainRoot})`}`, '', USABLE]
  lines.push(...(here.length === 0 ? ['  none'] : here.flatMap(s => [`  ${s.name}: ${s.description} (added in ${s.home}, by ${s.by})`, `    level: ${LEVEL_WORDS[s.level]}`, ...(s.programs.length === 0 ? [] : [`    ${ONLY}${s.programs.join(', ')}`]), ...ruleLines(s, '    ')])))
  const mine = l.grants.filter(g => grantReaches(g, ws))
  lines.push('', 'Allowed here from other folders:', ...(mine.length === 0 ? ['  none'] : mine.map(g => `  ${g.name}: ${reach(g, ws)} (${g.key})`)))
  const others = l.secrets.filter(s => !here.includes(s))
  if (others.length > 0) lines.push('', 'Known, not usable here:', ...others.map(s => `  ${s.name}: added in ${s.home} (to allow it here: /secret grant ${s.name})`))
  return lines.join('\n')
}

/** Where a grant that reaches here allows its secret. One for a folder also covers the folders below it. */
const reach = (g: Grant, ws: Workspace): string =>
  g.kind === 'repo' ? 'allowed in all worktrees of this repo' : pathCovers(ws.root, g.key) ? 'allowed in this folder' : 'allowed in a folder above this one'

const USABLE = 'Usable here:'
const ONLY = 'only with: '

/** `good`, `warn`, `bad`: how much a level or a rule holds back. */
type ListTone = 'head' | 'name' | 'dim' | 'good' | 'warn' | 'bad'
type ListPart = { text: string; tone?: ListTone }
/** The parts put together are the line without its indent: nothing is left out or added. */
export type ListRow = { indent: number; parts: ListPart[] }

const RULE = /^(rule \d+ \((ask|block)\):)(.*)$/
const LEVEL = /^(level: )([^;]*)(.*)$/
const NAMED = /^([A-Z][A-Z0-9_]*_[a-z0-9]{6})(: .*)$/
/** The place at the end of a line: where a secret was added, or the folder of a grant. */
const PLACE = / \((?:added in [^()]*, by (?:agent|person)|\/[^()]*)\)$/

function partsOf(line: string, isUsable: boolean): ListPart[] {
  const rule = RULE.exec(line)
  if (rule !== null) return [{ text: rule[1] as string, tone: rule[2] === 'block' ? 'bad' : 'warn' }, { text: rule[3] as string }]
  const level = LEVEL.exec(line)
  if (level !== null) return [{ text: level[1] as string, tone: 'dim' }, { text: level[2] as string, tone: level[2] === LEVEL_WORDS.open ? 'warn' : 'good' }, { text: level[3] as string }]
  if (line.startsWith(ONLY)) return [{ text: ONLY, tone: 'dim' }, { text: line.slice(ONLY.length) }]
  const named = NAMED.exec(line)
  if (named === null) return [{ text: line, tone: 'dim' }]
  const rest = named[2] as string
  if (!isUsable) return [{ text: line, tone: 'dim' }]
  const at = PLACE.exec(rest)?.index ?? rest.length
  return [{ text: named[1] as string, tone: 'name' }, { text: rest.slice(0, at) }, { text: rest.slice(at), tone: 'dim' }]
}

/** The rows of a list, or undefined for any other answer of the command. */
export function listRows(text: string): ListRow[] | undefined {
  if (!text.startsWith('Workspace: ') || !text.includes(`\n${USABLE}\n`)) return undefined
  let isUsable = true
  return text.split('\n').map((line): ListRow => {
    const indent = line.length - line.trimStart().length
    if (indent > 0) return { indent, parts: partsOf(line.slice(indent), isUsable).filter(p => p.text !== '') }
    if (line.startsWith('Known, ')) isUsable = false
    const end = line.startsWith('Workspace: ') ? 'Workspace:'.length : line.length
    return { indent, parts: [{ text: line.slice(0, end), tone: 'head' }, { text: line.slice(end) }] }
  })
}
