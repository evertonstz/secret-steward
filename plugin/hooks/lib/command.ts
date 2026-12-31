import { isName } from './names.js'
import { visiblePath } from './visible.js'
import { type Level, LEVELS, type Secret } from './registry.js'
import { isKind, LEVEL_MEANS, LEVEL_WORDS, ruleLines, type RuleKind } from './rules.js'

/** What a command that names only the secret shows. */
type Setting = 'level' | 'programs' | 'description' | 'rules'

type Parsed =
  | { kind: 'add'; base: string; description: string }
  | { kind: 'list' }
  | { kind: 'grant'; name: string; repo: boolean }
  | { kind: 'revoke'; name: string }
  | { kind: 'rm'; name: string }
  | { kind: 'edit'; name: string; description: string }
  | { kind: 'set'; name: string }
  | { kind: 'window' }
  | { kind: 'page'; new: boolean }
  | { kind: 'page-forget' }
  | { kind: 'place'; place: 'mac' | 'page' | undefined }
  | { kind: 'log' }
  | { kind: 'checkers' }
  | { kind: 'checker-key' }
  | { kind: 'checker-add'; name: string; path: string }
  | { kind: 'checker-trust' | 'checker-rm'; name: string }
  | { kind: 'rule-add'; name: string; rule: RuleKind; text: string }
  | { kind: 'rule-kind'; name: string; id: number; rule: RuleKind }
  | { kind: 'rule-rm'; name: string; id: number }
  | { kind: 'level'; name: string; level: Level }
  | { kind: 'programs'; name: string; programs: string[] }
  | { kind: 'show'; name: string; what: Setting }
  | { kind: 'allow' }
  | { kind: 'help' }
  | { kind: 'error'; error: string }

const NAME_USAGE = 'with a full name such as GITHUB_TOKEN_x7k2p9 (see /secret list)'
const RULE_USAGE = [
  `/secret rule add <NAME> block|ask <text>, ${NAME_USAGE}`,
  `/secret rule kind <NAME> <id> block|ask`,
  `/secret rule rm <NAME> <id>`,
].join('\n')

// The words a person may type for a level: the first is the one to show, the helper's own names work too.
export const LEVEL_TYPED: Record<Level, string> = { open: 'no-prompt', session: 'once', always: 'always' }
const LEVEL_INPUT: Record<string, Level> = { 'no-prompt': 'open', open: 'open', once: 'session', 'once-per-session': 'session', session: 'session', always: 'always', 'always-ask': 'always' }
const LEVEL_USAGE = `/secret level <NAME> no-prompt|once|always, ${NAME_USAGE}`
const PROGRAMS_USAGE = `/secret programs <NAME> any, or /secret programs <NAME> <program>..., ${NAME_USAGE}`

/** Names a command had before. They keep working; help and the guide show the new ones. */
export const OLD_NAMES: Record<string, string> = { allow: 'allow-refused', 'run-once': 'allow-refused', edit: 'describe', set: 'value' }

type Command = { usage: string; does: string }
/** Every command, by what the person wants to do. The help is made from it, and `languages.rs` looks for each usage in the guide. */
export const COMMANDS: { group: string; commands: Command[] }[] = [
  {
    group: 'Add and see',
    commands: [
      { usage: '/secret', does: 'open a window with your secrets, to see and change them' },
      { usage: '/secret add <BASE_NAME> <what it is for>', does: 'store a new secret; you type the value in a window' },
      { usage: '/secret list', does: 'the secrets, and what limits each one' },
      { usage: '/secret help', does: 'these commands' },
    ],
  },
  {
    group: 'Change one',
    commands: [
      { usage: '/secret describe <NAME> <what it is for>', does: 'change its description' },
      { usage: '/secret value <NAME>', does: 'type a new value' },
      { usage: '/secret rm <NAME>', does: 'delete it and its value' },
    ],
  },
  {
    group: 'Limit it, or lift a limit',
    commands: [
      { usage: '/secret level <NAME> no-prompt|once|always', does: 'when it asks for your touch' },
      { usage: '/secret programs <NAME> <program>...', does: 'only these programs may use it' },
      { usage: '/secret programs <NAME> any', does: 'any program may use it' },
      { usage: '/secret rules <NAME>', does: 'see its rules' },
      { usage: '/secret rule add <NAME> block|ask <text>', does: 'block refuses a command that breaks the rule, ask stops it for you' },
      { usage: '/secret rule kind <NAME> <id> block|ask', does: 'change a rule from one to the other' },
      { usage: '/secret rule rm <NAME> <id>', does: 'delete a rule' },
    ],
  },
  {
    group: 'Where it works',
    commands: [
      { usage: '/secret grant <NAME> [repo]', does: 'allow it in this folder, or in all worktrees of this repo' },
      { usage: '/secret revoke <NAME>', does: 'stop allowing it in this folder' },
    ],
  },
  {
    group: 'Answer from a browser or your phone',
    commands: [
      { usage: '/secret page', does: 'open the page where questions can be answered, here or on the device Rex shows this terminal on; none while a paired tab has it open' },
      { usage: '/secret page new', does: 'open the page in another tab, also while a paired one has it open' },
      { usage: '/secret place mac|page', does: 'where questions are asked first; the page answers only what a click may' },
      { usage: '/secret page forget', does: 'remove the passkeys that may pair the page' },
    ],
  },
  { group: 'After a refusal', commands: [{ usage: '/secret allow-refused', does: 'let the last refused command run one time, unchanged, within 10 minutes; the rule stays' }] },
  {
    group: 'What checks your commands',
    commands: [
      { usage: '/secret checkers', does: 'what checks a command that uses a secret' },
      { usage: '/secret checker key <name>', does: 'type the key of a checker that needs one: jev, a faster first check' },
      { usage: '/secret checker add <name> <path>', does: 'let a program of yours check commands too; it can only stop them' },
      { usage: '/secret checker trust <name>', does: 'let it also clear a command, until its file changes' },
      { usage: '/secret checker rm <name>', does: 'remove it; jev removes the key' },
    ],
  },
]

const EXAMPLES = ['/secret add GITHUB_TOKEN repo scope, for gh', '/secret programs GITHUB_TOKEN_x7k2p9 any']

export const HELP = [
  ...COMMANDS.flatMap(({ group, commands }) => [`${group}:`, ...commands.map(c => `  ${c.usage}: ${c.does}`), '']),
  'Examples:',
  ...EXAMPLES.map(e => `  ${e}`),
  '',
  '<NAME> is the full name in /secret list. A command that changes something shows what is set now when you leave out the new setting.',
].join('\n')

/** What is set now and the whole commands that change it, for a command that named only the secret. */
export function showSetting(s: Pick<Secret, 'name' | 'level' | 'programs' | 'description' | 'rules'>, what: Setting): string {
  switch (what) {
    case 'level':
      return [`${s.name} is at "${LEVEL_WORDS[s.level]}": ${LEVEL_MEANS[s.level]}.`, 'To change it:', ...LEVELS.filter(l => l !== s.level).map(l => `  /secret level ${s.name} ${LEVEL_TYPED[l]}: ${LEVEL_MEANS[l]}`)].join('\n')
    case 'description':
      return [`${s.name} is described as: ${s.description}`, 'To change it:', `  /secret describe ${s.name} <what it is for>`].join('\n')
    case 'rules': {
      const add = `  /secret rule add ${s.name} block|ask <text>: add a rule`
      if (s.rules.length === 0) return [`${s.name} has no rules.`, 'To change that:', add].join('\n')
      const change = s.rules.flatMap(r => {
        const other = r.kind === 'block' ? 'ask' : 'block'
        return [`  /secret rule kind ${s.name} ${r.id} ${other}: make rule ${r.id} ${other === 'ask' ? 'an ask' : 'a block'} rule`, `  /secret rule rm ${s.name} ${r.id}: delete rule ${r.id}`]
      })
      return [`Rules of ${s.name}:`, ...ruleLines(s), 'To change them:', add, ...change].join('\n')
    }
    case 'programs': {
      const limited = s.programs.length > 0
      return [
        limited ? `Only these programs may use ${s.name}: ${s.programs.map(visiblePath).join(', ')}` : `Any program may use ${s.name}.`,
        'To change it:',
        ...(limited ? [`  /secret programs ${s.name} any: any program may use it`] : []),
        `  /secret programs ${s.name} <program>...: only the programs you name${limited ? ', in place of this list' : ''}`,
      ].join('\n')
    }
  }
}

/** The checkers that take a key, each typed in the helper's box (D105). */
const KEYED = ['jev']
const CHECKER_USAGE = ['/secret checker key <name>', '/secret checker add <name> <path>', '/secret checker trust <name>', '/secret checker rm <name>'].join('\n')

/** A missing argument shows the checkers, with the whole commands that change them. */
function parseChecker([sub, name, path, ...more]: string[]): Parsed {
  if (sub === undefined || (['key', 'add', 'trust', 'rm'].includes(sub) && name === undefined) || (sub === 'add' && path === undefined)) return { kind: 'checkers' }
  if (sub === 'key') {
    if (KEYED.includes(name as string) && path === undefined) return { kind: 'checker-key' }
    return { kind: 'error', error: `Name the checker. Only Jev takes a key: ${KEYED.map(k => `/secret checker key ${k}`).join(', ')}` }
  }
  if (sub === 'add' && name !== undefined && path !== undefined) return { kind: 'checker-add', name, path: [path, ...more].join(' ') }
  if ((sub === 'trust' || sub === 'rm') && name !== undefined && path === undefined) return { kind: `checker-${sub}`, name }
  return { kind: 'error', error: `usage:\n${CHECKER_USAGE}` }
}

const isId = (v: string | undefined): v is string => v !== undefined && /^[1-9]\d*$/.test(v)

/** A missing argument after the name shows the rules, with the whole commands that change them. */
function parseRule(rest: string[]): Parsed {
  const [sub, name, a, b, ...words] = rest
  const usage: Parsed = { kind: 'error', error: `usage:\n${RULE_USAGE}` }
  if (name === undefined || !isName(name)) return usage
  const isShort = (sub === 'add' && (a === undefined || (isKind(a) && b === undefined))) || (sub === 'kind' && (a === undefined || (isId(a) && b === undefined))) || (sub === 'rm' && a === undefined)
  if (isShort) return { kind: 'show', name, what: 'rules' }
  if (sub === 'add') return isKind(a) && b !== undefined ? { kind: 'rule-add', name, rule: a, text: [b, ...words].join(' ') } : usage
  if (sub === 'kind') return isId(a) && isKind(b) && words.length === 0 ? { kind: 'rule-kind', name, id: Number(a), rule: b } : usage
  if (sub === 'rm') return isId(a) && b === undefined ? { kind: 'rule-rm', name, id: Number(a) } : usage
  return usage
}

/** The arguments of `/secret`. A missing or malformed argument is an error to show; an unknown word is the help. */
export function parseCommand(args: string): Parsed {
  const [typed = '', ...rest] = args.trim().split(/\s+/).filter(Boolean)
  const verb = OLD_NAMES[typed] ?? typed
  switch (verb) {
    case 'add': {
      const [base, ...words] = rest
      if (base === undefined) return { kind: 'error', error: 'usage: /secret add <BASE_NAME> <what it is for>, for example /secret add GITHUB_TOKEN repo scope, for gh' }
      return { kind: 'add', base, description: words.join(' ') }
    }
    case 'list':
      return { kind: 'list' }
    case 'rules': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret rules <NAME>, ${NAME_USAGE}` }
      return { kind: 'show', name, what: 'rules' }
    }
    case 'rule':
      return parseRule(rest)
    case 'level': {
      const [name, word] = rest
      if (name !== undefined && isName(name) && word === undefined) return { kind: 'show', name, what: 'level' }
      const level = word === undefined ? undefined : LEVEL_INPUT[word.toLowerCase()]
      if (name === undefined || !isName(name) || level === undefined || rest.length > 2) return { kind: 'error', error: `usage: ${LEVEL_USAGE}` }
      return { kind: 'level', name, level }
    }
    case 'programs': {
      const [name, ...words] = rest
      if (name !== undefined && isName(name) && words.length === 0) return { kind: 'show', name, what: 'programs' }
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: ${PROGRAMS_USAGE}` }
      if (words.length === 1 && words[0]!.toLowerCase() === 'any') return { kind: 'programs', name, programs: [] }
      return { kind: 'programs', name, programs: [...new Set(words)] }
    }
    case 'allow-refused':
      return { kind: 'allow' }
    case 'describe': {
      const [name, ...words] = rest
      if (name !== undefined && isName(name) && words.length === 0) return { kind: 'show', name, what: 'description' }
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret describe <NAME> <what it is for>, ${NAME_USAGE}` }
      return { kind: 'edit', name, description: words.join(' ') }
    }
    case 'value': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret value <NAME>, ${NAME_USAGE}` }
      return { kind: 'set', name }
    }
    case 'grant':
    case 'revoke':
    case 'rm': {
      const name = rest[0]
      if (name === undefined || !isName(name)) return { kind: 'error', error: `usage: /secret ${verb} <NAME>${verb === 'grant' ? ' [repo]' : ''}, ${NAME_USAGE}` }
      return verb === 'grant' ? { kind: 'grant', name, repo: rest[1] === 'repo' } : { kind: verb, name }
    }
    case 'log':
      return { kind: 'log' }
    case 'checkers':
      return { kind: 'checkers' }
    case 'checker':
      return parseChecker(rest)
    case 'page':
      if (rest.length === 0) return { kind: 'page', new: false }
      if (rest.length === 1 && rest[0] === 'new') return { kind: 'page', new: true }
      if (rest.length === 1 && rest[0] === 'forget') return { kind: 'page-forget' }
      return { kind: 'error', error: 'usage: /secret page, /secret page new, or /secret page forget' }
    case 'place': {
      const [where, ...more] = rest
      if (more.length > 0 || (where !== undefined && where !== 'mac' && where !== 'page')) return { kind: 'error', error: 'usage: /secret place mac|page' }
      return { kind: 'place', place: where }
    }
    case '':
      return { kind: 'window' }
    default:
      return { kind: 'help' }
  }
}
