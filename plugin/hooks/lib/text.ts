import { DESCRIPTION_GUIDE, DESCRIPTION_MAX } from './describe.js'
import type { Checkers } from './helper.js'
import { LEVEL_WORDS, RULE_NARROW, RULE_TEXT_MAX, RULES_GUIDE, RULES_MAX, ruleLines } from './rules.js'
import { visiblePath } from './visible.js'
import { type Grant, isUsable, LEVELS, PROGRAMS_MAX, type Secret, type Who, type Workspace } from './registry.js'

export const toolFull = (name: string): string => `mcp__secret-steward__${name}`

const LEVEL_GUIDE =
  'level: optional, a suggestion for how the secret is guarded: "open" (no prompt), "session" (the first command that uses it waits for the person\'s touch, once per session) or "always" (every command waits for a touch). The person chooses in the window; your suggestion is marked as yours.'
const PROGRAMS_GUIDE = `programs: optional, at most ${PROGRAMS_MAX}: the only programs the secret may be used with, each a bare name (psql) or an absolute path. A secret with programs accepts only a plain call of one of them: no pipes, redirections or other commands around it. Leave it out for any program.`

export const TOOL_DESCRIPTION = [
  "Asks the person for a credential you need (an API token, a password, a key) and stores it in the secret-steward helper's store. You never see the value: you get a name and use it in Bash as $NAME.",
  "Call it when a task needs a credential that list_secrets does not show. One window of the helper shows the person your request; there they choose how the secret is guarded and type the value. It closes after a minute without activity. Do not ask the person to paste a credential into the chat.",
  `base_name: what the credential is, in capitals with underscores (GITHUB_TOKEN). The tool adds a random suffix and answers the full name.`,
  DESCRIPTION_GUIDE,
  LEVEL_GUIDE,
  PROGRAMS_GUIDE,
  'The person sees the description, the level, the programs and the rules side by side: say each thing once, and do not repeat the programs or the level in the description or in a rule.',
  `rules: optional, at most ${RULES_MAX}, each { kind: "block" | "ask", rule }. A rule says how the secret may be used: "block" refuses a command that breaks it, "ask" stops that command for the person to approve. Suggest rules from what you know about the service or remember from earlier sessions (a past incident, a project convention, answers that hold other credentials and must not be saved or printed, a branch or host that must stay out of reach). ${RULE_NARROW} Suggest none when you have no reason to. The person sees each rule, marked as yours, and can keep them or not; they are stored only if the value is.`,
  'The answer says whether it was stored and which rules were kept; if the person declined or cancelled, do not ask again until they say so.',
].join('\n')

const NAME_PROPERTY = { type: 'string', description: 'The full secret name, with its suffix, as list_secrets shows it (GITHUB_TOKEN_x7k2p9).' } as const
const DESCRIPTION_PROPERTY = {
  type: 'string',
  maxLength: DESCRIPTION_MAX,
  description: `One line, at most ${DESCRIPTION_MAX} characters: what it is for and which service. No value.`,
} as const

const LEVEL_PROPERTY = { type: 'string', enum: [...LEVELS], description: 'open: no prompt. session: once per session. always: a touch for every command.' } as const
const PROGRAMS_PROPERTY = {
  type: 'array',
  maxItems: PROGRAMS_MAX,
  items: { type: 'string' },
  description: 'The only programs the secret may be used with: bare names or absolute paths. Empty: any program.',
} as const

const INPUT_SCHEMA = {
  type: 'object',
  properties: {
    base_name: { type: 'string', description: 'What the credential is, capitals and underscores, for example GITHUB_TOKEN.' },
    description: DESCRIPTION_PROPERTY,
    level: LEVEL_PROPERTY,
    programs: PROGRAMS_PROPERTY,
    rules: {
      type: 'array',
      maxItems: RULES_MAX,
      description: 'Optional usage rules to suggest for this secret.',
      items: {
        type: 'object',
        properties: {
          kind: { type: 'string', enum: ['block', 'ask'], description: 'block: refuse a command that breaks the rule. ask: stop it for the person to approve.' },
          rule: { type: 'string', maxLength: RULE_TEXT_MAX, description: `One line, at most ${RULE_TEXT_MAX} characters: what the secret must not be used for, or what needs the person.` },
        },
        required: ['kind', 'rule'],
        additionalProperties: false,
      },
    },
  },
  required: ['base_name', 'description'],
  additionalProperties: false,
} as const

type ToolSpec = { name: string; description: string; inputSchema: Record<string, unknown> }

/** The tools the model gets (D25), one job each. The value is never in an input or an answer. */
export const TOOLS: readonly ToolSpec[] = [
  { name: 'request_secret', description: TOOL_DESCRIPTION, inputSchema: INPUT_SCHEMA },
  {
    name: 'list_secrets',
    description:
      'Lists every stored secret with its description, its level, its programs and its rules, and whether it is usable in this folder. It never asks the person and never shows a value. Call it before request_secret: a credential you need may exist already, perhaps in another folder (then call request_grant).',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  },
  {
    name: 'update_secret',
    description: [
      "Changes a stored secret: its description, its value, its programs, its level, or several. It asks the person to approve the change, and for a new value they type it into the helper's window. You never see a value.",
      'name: the full name from list_secrets. new_value: true to have the person type a new value under the same name. At least one of description, new_value, level and programs is required.',
      'level: only a stricter one than the current (open, then session, then always). Only the person can make a secret less strict, with /secret level. programs: only a list that is not wider than the current one; only the person can widen it, with /secret programs.',
      DESCRIPTION_GUIDE,
    ].join('\n'),
    inputSchema: {
      type: 'object',
      properties: {
        name: NAME_PROPERTY,
        description: DESCRIPTION_PROPERTY,
        new_value: { type: 'boolean', description: 'true: the person types a new value for this secret.' },
        level: LEVEL_PROPERTY,
        programs: PROGRAMS_PROPERTY,
      },
      required: ['name'],
      additionalProperties: false,
    },
  },
  {
    name: 'remove_secret',
    description:
      "Deletes a stored secret, its rules and its value in the helper's store. It asks the person to approve, and the value cannot be recovered, so call it only when the person wants the secret gone. You never see a value.",
    inputSchema: { type: 'object', properties: { name: NAME_PROPERTY }, required: ['name'], additionalProperties: false },
  },
  {
    name: 'request_grant',
    description:
      'Asks the person to let you use a secret that was added in another folder, in this folder or in all worktrees of this repo. It asks the person to approve. If they decline, do not ask again until they say so. You never see a value.',
    inputSchema: { type: 'object', properties: { name: NAME_PROPERTY }, required: ['name'], additionalProperties: false },
  },
  {
    name: 'add_rule',
    description: [
      'Proposes a usage rule for a stored secret. It asks the person to approve, showing the rule marked as yours. You can only add: the person changes or deletes rules.',
      `name: the full name from list_secrets. kind: "block" refuses a command that breaks the rule, "ask" stops that command for the person to approve. rule: one line, at most ${RULE_TEXT_MAX} characters, saying what must not happen. Never put a value in a rule; you never see one.`,
      RULES_GUIDE,
    ].join('\n'),
    inputSchema: {
      type: 'object',
      properties: {
        name: NAME_PROPERTY,
        kind: { type: 'string', enum: ['block', 'ask'], description: 'block: refuse. ask: stop for approval.' },
        rule: { type: 'string', maxLength: RULE_TEXT_MAX, description: `One line, at most ${RULE_TEXT_MAX} characters.` },
      },
      required: ['name', 'kind', 'rule'],
      additionalProperties: false,
    },
  },
]

/** How a secret is guarded, in one line: its level and, when it has them, its programs. */
const guardLine = (s: { level: Secret['level']; programs: readonly string[] }): string =>
  `level: ${LEVEL_WORDS[s.level]}${s.programs.length === 0 ? '' : `; only with: ${s.programs.join(', ')}`}`

/** One line per stored secret for `list_secrets`: what it is for, how it is guarded, and whether it can be used here. */
export function secretLines(secrets: readonly Secret[], grants: readonly Grant[], ws: Workspace): string {
  if (secrets.length === 0) return 'No secrets are stored yet.'
  return secrets
    .map(s => {
      const head = isUsable(s, grants, ws) ? `${s.name}: ${s.description} (usable here)` : `${s.name}: ${s.description} (not usable here; added in ${s.home}; call request_grant to use it)`
      return [head, `  ${guardLine(s)}`, ...ruleLines(s)].join('\n')
    })
    .join('\n')
}

/** The session section of the system prompt: the secrets usable in this folder, how each is guarded, and the rules for using them (D7, D10). */
export function promptSection(list: readonly Pick<Secret, 'name' | 'description' | 'rules' | 'level' | 'programs'>[]): string {
  const head =
    list.length === 0
      ? 'No secrets are available in this folder yet.'
      : ['Secrets you can use here (the value is never shown to you):', ...list.flatMap(s => [`- ${s.name}: ${s.description}`, `  ${guardLine(s)}`, ...ruleLines(s, '  ')])].join('\n')
  return [
    '# Secrets',
    head,
    'Rules:',
    "- Refer to a secret only as $NAME inside a Bash command. The variable exists only in the command's own shell: a program or script the command starts does not see it in its environment.",
    "- Pass it on the same line: VAR=\"$NAME\" program. Inside bash -c '...', process.env or os.environ it is empty unless you passed it.",
    '- When a tool expects a fixed variable name, pass it inline: GH_TOKEN="$GH_TOKEN_x7k2p9" gh api user.',
    "- Values are typed by the person into the secret-steward helper's window, never into the chat. Do not ask for one in chat.",
    "- Each secret has a level. no prompt: the command runs with no wait. once per session: the first command that uses it may wait for the person's touch (Touch ID or password), then the secret is open for the session. always ask: every command that uses it waits for a touch. A wait that nobody answers fails after 1 minute: then carry on with other work, or tell the person.",
    '- A secret with a program list accepts only a plain call of one of those programs: no pipes, redirections, `&&` or other commands around it. Run each step as its own command.',
    '- Never print, echo, log, write to a file or send a value anywhere except its own service on your own initiative. The helper checks every command before it runs, which takes a few seconds; one that could do so stops for the person to approve in the window of the helper.',
    '- If the person explicitly asks you to run such a command, run it as asked: it stops for their approval, which is their decision to make.',
    '- Write to a file only the text $NAME, never a value.',
    "- What you fetch with a secret can hold other credentials, and the helper hides only the secret's own value. Keep such a response, and anything built from it, in a pipe or a shell variable: do not print it or write it to a file unless the person asks. Names, values that are not secret and hashes are fine.",
    '- When you write a script that uses a secret, give it an ending that says its type (deploy.sh, report.py) and run it by its plain path, not through a variable. The rules check reads such a script; one it cannot read is more likely to stop for the person.',
    '- Where a program can read a value from standard input, prefer that to an argument: other programs of this user can read arguments.',
    '- A secret may have rules (listed under it). A command that breaks a block rule is refused; one that breaks an ask rule stops for the person. When a command is refused, change it so it follows the rule: do not work around it with a script or another tool, and do not try variations. After repeated refusals, stop and tell the person in chat.',
    '- Only the person can make a secret less strict, by typing a command. When that is needed, give them the whole command with the real name: /secret programs NAME any (any program may use it), /secret level NAME no-prompt|once|always, /secret rule rm NAME ID, /secret grant NAME (allow it in this folder), /secret allow-refused (the last refused command). The helper then asks them in its own window.',
    '- Never run the secret-steward program yourself; the plugin runs it. Use $NAME and the secret tools.',
    '- If you need a credential not listed here, call list_secrets: it may exist in another folder (then request_grant). Otherwise call request_secret. Do not ask the person to paste it into the chat.',
  ].join('\n')
}

/**
 * Why no secret can be used (D56): the helper is missing or not ours (`setup`), it is newer than the plugin this session loaded, so a
 * reload helps and `setup` does not (`reload`, D73), or what the helper itself said.
 */
export type Problem = 'setup' | 'reload' | { said: string }

const DOWN = 'secret-steward: the secret helper is missing, too old, not set up or not signed, so no secret can be used'
const INSTALL = '(after `brew install secret-steward`, or `brew upgrade secret-steward` if it is already installed)'
const OLD = 'secret-steward: this session runs an older secret-steward plugin than the installed helper, so no secret can be used'

/** The problem in one sentence for whoever reads it: the person can mend it, Claude can only ask them to. */
export function problemText(p: Problem, who: Who): string {
  if (typeof p === 'object') return `secret-steward: ${p.said}`
  if (p === 'setup') return who === 'person' ? `${DOWN}. Run \`secret-steward setup\` in a terminal ${INSTALL}.` : `${DOWN}; ask the person to run \`secret-steward setup\` in a terminal ${INSTALL}.`
  return who === 'person' ? `${OLD}. Type /reload-plugins in this session.` : `${OLD}; ask the person to type /reload-plugins in this session.`
}

/** The session section when no secret can be used (D56). */
export const helperSection = (p: Problem): string => `# Secrets\n${problemText(p, 'agent')} Do not read or ask for a credential another way.`

export const OLD_TIP = 'The helper was updated, and this session still runs the older plugin. Type /reload-plugins to use secrets here.'

/** For the person alone (they run setup, Claude cannot): a downloaded version is not in use yet. */
export const updateTip = (version: string): string => `${version} is ready. Run in a terminal: secret-steward setup`

export const helperRefusal = (names: readonly string[], p: Problem): string => `${problemText(p, 'agent')} This command names ${names.join(', ')}.`

/** Monitor runs a shell command too, but its output never passes through the helper, so no secret goes there. */
export const monitorRefusal = (names: readonly string[]): string =>
  `secret-steward: this command names ${names.join(', ')}, and Monitor cannot use a secret. Run it in Bash instead, with run_in_background when it takes long.`

/** A command that names the helper program or its path: only the plugin runs it. */
export const HELPER_MENTION =
  'secret-steward: only the plugin runs the secret helper. Use the secret as $NAME in a Bash command, or call the secret tools (list_secrets, request_secret); do not run the secret-steward program yourself.'

/** The answer to a weaker level asked for by Claude: only the person may loosen a secret (D44). */
export const ONLY_PERSON_LEVEL = 'secret-steward: only the person can make a secret less strict, by typing /secret level <NAME> no-prompt|once|always. You can only make a level stricter.'
export const ONLY_PERSON_PROGRAMS = 'secret-steward: only the person can widen the programs of a secret, by typing /secret programs <NAME> any, or the whole new list after the name. You can only make the list narrower.'

export const keychainReason = (): string => 'secret-steward: this command reads the secret store directly (a Keychain read or a keychain dump).'

/** The transcript row for a command that ran with secrets from the store. The engine adds the plugin name to a row. */
export const usedLine = (names: readonly string[]): string => `used ${names.join(', ')} from the secret store`

export const autoModeReason = (names: readonly string[]): string =>
  `secret-steward: this command runs ${names.join(', ')} through the secret helper, so auto mode cannot review it. Approve only if it should run.`

/** Why a change was not made, for whoever asked. `why`: the helper's own sentence, with what the person wrote when they said no. */
export function notDone(error: string, why: string, who: Who): string {
  if (who === 'person') return error === 'declined' ? 'Nothing changed: you kept it as it was.' : error === 'timeout' ? 'Nothing changed: nobody answered in time.' : `${why} Nothing was changed.`
  return `${why} Nothing was changed.${error === 'declined' ? ' Do not ask again unless they say so.' : ''}`
}

/** The log is read in no session: not by Claude, and so not by a command in its chat (D99). */
export const LOG_TEXT = 'The log of commands is not shown here. Type in a terminal outside Claude Code: secret-steward log'

/** The checkers, with the whole commands that change them. */
export function checkersText(c: Checkers): string {
  return [
    'Every command that uses a secret is checked by:',
    c.jev ? '  Jev: settles the clear cases (to remove its key: /secret checker rm jev)' : '  Jev: off, it has no key (to add one: /secret checker key jev)',
    '  Claude, through your Claude Code: judges the rest, and the rules',
    ...c.programs.map(p => `  ${p.name}: ${visiblePath(p.path)}, ${p.isTrusted ? 'trusted: it can stop and clear a command (' : `not trusted: it can only stop a command (to trust it: /secret checker trust ${p.name}; `}to remove it: /secret checker rm ${p.name})`),
    'To let a program of yours check too: /secret checker add <name> <path>',
  ].join('\n')
}

export const unknownSecret = (name: string, who: Who = 'agent'): string => `No secret named ${name.slice(0, 64)}. ${who === 'person' ? 'See the names with /secret list.' : 'Call list_secrets for the names.'}`

export const denyGrant = (name: string): string =>
  `secret-steward: the person did not allow ${name} in this folder. Do not retry. Tell them to type /secret grant ${name} if they want it.`
