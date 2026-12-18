import { isName } from './names.js'
import { checkPrograms, type Level } from './registry.js'
import { isKind, type RuleKind } from './rules.js'

export type Parsed =
  | { kind: 'add'; base: string; description: string }
  | { kind: 'list' }
  | { kind: 'grant'; name: string; repo: boolean }
  | { kind: 'revoke'; name: string }
  | { kind: 'rm'; name: string }
  | { kind: 'edit'; name: string; description: string }
  | { kind: 'set'; name: string }
  | { kind: 'log'; n: number }
  | { kind: 'rules'; name: string }
  | { kind: 'rule-add'; name: string; rule: RuleKind; text: string }
  | { kind: 'rule-kind'; name: string; id: number; rule: RuleKind }
  | { kind: 'rule-rm'; name: string; id: number }
  | { kind: 'level'; name: string; level: Level }
  | { kind: 'programs'; name: string; programs: string[] }
  | { kind: 'allow' }
  | { kind: 'help' }
  | { kind: 'error'; error: string }

const DEFAULT_LOG = 20
const NAME_USAGE = 'with a full name such as GITHUB_TOKEN_x7k2p9 (see /secret list)'
const RULE_USAGE = [
  `/secret rule add <NAME> block|ask <text>, ${NAME_USAGE}`,
  `/secret rule kind <NAME> <id> block|ask`,
  `/secret rule rm <NAME> <id>`,
].join('\n')

// The words a person may type for a level: the helper's names and the plain ones.
const LEVEL_INPUT: Record<string, Level> = { open: 'open', 'no-prompt': 'open', session: 'session', once: 'session', always: 'always' }
const LEVEL_USAGE = `/secret level <NAME> open|session|always (or no-prompt, once, always), ${NAME_USAGE}`
const PROGRAMS_USAGE = `/secret programs <NAME> <program>... | any, ${NAME_USAGE}; a program is a bare name such as psql or an absolute path, at most 8`

const isId = (v: string | undefined): v is string => v !== undefined && /^[1-9]\d*$/.test(v)

function parseRule(rest: string[]): Parsed {
  const [sub, name, a, b, ...words] = rest
  const usage: Parsed = { kind: 'error', error: `usage:\n${RULE_USAGE}` }
  if (name === undefined || !isName(name)) return usage
  if (sub === 'add') return isKind(a) && b !== undefined ? { kind: 'rule-add', name, rule: a, text: [b, ...words].join(' ') } : usage
  if (sub === 'kind') return isId(a) && isKind(b) && words.length === 0 ? { kind: 'rule-kind', name, id: Number(a), rule: b } : usage
  if (sub === 'rm') return isId(a) && b === undefined ? { kind: 'rule-rm', name, id: Number(a) } : usage
  return usage
}

/** The arguments of `/secret`. A missing or malformed argument is an error to show; an unknown word is the help. */
export function parseCommand(args: string): Parsed {
  const [verb = '', ...rest] = args.trim().split(/\s+/).filter(Boolean)
  switch (verb) {
    case 'add': {
      const [base, ...words] = rest
      if (base === undefined) return { kind: 'error', error: 'usage: /secret add <BASE_NAME> <description>' }
      return { kind: 'add', base, description: words.join(' ') }
    }
    case 'list':
      return { kind: 'list' }
    case 'rules': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret rules <NAME>, ${NAME_USAGE}` }
      return { kind: 'rules', name }
    }
    case 'rule':
      return parseRule(rest)
    case 'level': {
      const [name, word] = rest
      const level = word === undefined ? undefined : LEVEL_INPUT[word.toLowerCase()]
      if (name === undefined || !isName(name) || level === undefined || rest.length > 2) return { kind: 'error', error: `usage: ${LEVEL_USAGE}` }
      return { kind: 'level', name, level }
    }
    case 'programs': {
      const [name, ...words] = rest
      if (name === undefined || !isName(name) || words.length === 0) return { kind: 'error', error: `usage: ${PROGRAMS_USAGE}` }
      if (words.length === 1 && words[0]!.toLowerCase() === 'any') return { kind: 'programs', name, programs: [] }
      const checked = checkPrograms(words)
      if ('error' in checked) return { kind: 'error', error: checked.error }
      return { kind: 'programs', name, programs: checked.programs }
    }
    case 'allow':
      return { kind: 'allow' }
    case 'edit': {
      const [name, ...words] = rest
      if (name === undefined || !isName(name) || words.length === 0) return { kind: 'error', error: `usage: /secret edit <NAME> <description>, ${NAME_USAGE}` }
      return { kind: 'edit', name, description: words.join(' ') }
    }
    case 'set': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: 'usage: /secret set <NAME>, with a full name such as GITHUB_TOKEN_x7k2p9 (see /secret list)' }
      return { kind: 'set', name }
    }
    case 'grant':
    case 'revoke':
    case 'rm': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret ${verb} <NAME>${verb === 'grant' ? ' [repo]' : ''}, with a full name such as GITHUB_TOKEN_x7k2p9 (see /secret list)` }
      return verb === 'grant' ? { kind: 'grant', name, repo: rest[1] === 'repo' } : { kind: verb, name }
    }
    case 'log': {
      if (rest[0] === undefined) return { kind: 'log', n: DEFAULT_LOG }
      const n = Number(rest[0])
      if (!Number.isInteger(n) || n < 1) return { kind: 'error', error: 'usage: /secret log [n], n a positive whole number' }
      return { kind: 'log', n }
    }
    default:
      return { kind: 'help' }
  }
}
