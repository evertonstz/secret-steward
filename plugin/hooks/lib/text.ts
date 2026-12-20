import { DESCRIPTION_GUIDE, DESCRIPTION_MAX } from './describe.js'
import type { Digest } from './digest.js'
import type { Unread } from './files.js'
import { couldNotCheckRulesReason, LEVEL_WORDS, RULE_NARROW, RULE_TEXT_MAX, ruleAskText, RULES_GUIDE, ruleSentence, ruleUnclearText, RULES_MAX, ruleLines, type RuleRef } from './rules.js'
import { type Grant, isUsable, LEVELS, PROGRAMS_MAX, type Secret, type Workspace } from './registry.js'

export const toolFull = (name: string): string => `mcp__secret-steward__${name}`

const LEVEL_GUIDE =
  'level: optional, a suggestion for how the secret is guarded: "open" (no prompt), "session" (the first command that uses it waits for the person\'s touch, once per session) or "always" (every command waits for a touch). The person chooses in a dialog; your suggestion is shown first and marked as yours.'
const PROGRAMS_GUIDE = `programs: optional, at most ${PROGRAMS_MAX}: the only programs the secret may be used with, each a bare name (psql) or an absolute path. A secret with programs accepts only a plain call of one of them: no pipes, redirections or other commands around it. Leave it out for any program.`

export const TOOL_DESCRIPTION = [
  "Asks the person for a credential you need (an API token, a password, a key) and stores it in the secret-steward helper's store. You never see the value: you get a name and use it in Bash as $NAME.",
  "Call it when a task needs a credential that list_secrets does not show. It first asks the person to approve the request and choose how the secret is guarded, then waits for them to type the value into the helper's window (5 minutes by default). Do not ask the person to paste a credential into the chat.",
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

export const INPUT_SCHEMA = {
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

export type ToolSpec = { name: string; description: string; inputSchema: Record<string, unknown> }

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
      'name: the full name from list_secrets. kind: "block" refuses a command that breaks the rule, "ask" stops that command for the person to approve. rule: one line, at most 240 characters, saying what must not happen. Never put a value in a rule; you never see one.',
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
export const guardLine = (s: { level: Secret['level']; programs: readonly string[] }): string =>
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
    '- Never print, echo, log, write to a file or send a value anywhere except its own service on your own initiative. A command that could do so stops for the person to approve.',
    '- If the person explicitly asks you to run such a command, run it as asked: it stops for their approval, which is their decision to make.',
    '- Write to a file only the text $NAME, never a value.',
    "- What you fetch with a secret can hold other credentials, and the helper hides only the secret's own value. Keep such a response, and anything built from it, in a pipe or a shell variable: do not print it or write it to a file unless the person asks. Names, values that are not secret and hashes are fine.",
    '- When you write a script that uses a secret, give it an ending that says its type (deploy.sh, report.py) and run it by its plain path, not through a variable. The rules check reads such a script; one it cannot read is more likely to stop for the person.',
    '- Where a program can read a value from standard input, prefer that to an argument: other programs of this user can read arguments.',
    '- A secret may have rules (listed under it). A command that breaks a block rule is refused; one that breaks an ask rule stops for the person. When a command is refused, change it so it follows the rule: do not work around it with a script or another tool, and do not try variations. After repeated refusals, stop and tell the person in chat.',
    '- Never run the secret-steward program yourself; the plugin runs it. Use $NAME and the secret tools.',
    '- If you need a credential not listed here, call list_secrets: it may exist in another folder (then request_grant). Otherwise call request_secret. Do not ask the person to paste it into the chat.',
  ].join('\n')
}

/** The session section when the helper cannot be used (D56). `why`: HELPER_SETUP or PLUGIN_OLD. */
export const helperSection = (why: string): string => `# Secrets\n${why} Do not read or ask for a credential another way.`

/** One sentence for a command, a tool or /secret when the helper cannot be used (D56). */
export const HELPER_SETUP =
  'secret-steward: the secret helper is missing, too old, not set up or not signed, so no secret can be used; ask the person to run `secret-steward setup` in a terminal (after `brew install secret-steward`, or `brew upgrade secret-steward` if it is already installed).'

/** The helper is newer than the plugin this session loaded: `setup` would not help, a reload does (D73). */
export const PLUGIN_OLD =
  'secret-steward: this session runs an older secret-steward plugin than the installed helper, so no secret can be used; ask the person to type /reload-plugins in this session.'

export const OLD_TIP = 'The helper was updated, and this session still runs the older plugin. Type /reload-plugins to use secrets here.'

/** For the person alone (they run setup, Claude cannot): a downloaded version is not in use yet. */
export const updateTip = (version: string): string => `${version} is ready. Run in a terminal: secret-steward setup`

/** `why`: HELPER_SETUP or PLUGIN_OLD. */
export const helperRefusal = (names: readonly string[], why: string): string => `${why} This command names ${names.join(', ')}.`

/** Monitor runs a shell command too, but its output never passes through the helper, so no secret goes there. */
export const monitorRefusal = (names: readonly string[]): string =>
  `secret-steward: this command names ${names.join(', ')}, and Monitor cannot use a secret. Run it in Bash instead, with run_in_background when it takes long.`

/** What the helper's window says of a command that `/secret allow` let through. */
export const ALLOWED_WARNING = 'Allowed by the person, not checked.'

/** A command that names the helper program or its path: only the plugin runs it. */
export const HELPER_MENTION =
  'secret-steward: only the plugin runs the secret helper. Use the secret as $NAME in a Bash command, or call the secret tools (list_secrets, request_secret); do not run the secret-steward program yourself.'

/** The answer to a weaker level asked for by Claude: only the person may loosen a secret (D44). */
export const ONLY_PERSON_LEVEL = 'secret-steward: only the person can make a secret less strict, by typing /secret level <NAME> open|session|always. You can only make a level stricter.'
export const ONLY_PERSON_PROGRAMS = 'secret-steward: only the person can widen the programs of a secret, by typing /secret programs <NAME> <program>... or any. You can only make the list narrower.'

export const keychainReason = (): string => 'secret-steward: this command reads the secret store directly (a Keychain read or a keychain dump).'

const leakSentence = (names: readonly string[], why?: string): string =>
  `this command may expose ${names.join(', ')} (the value could be printed, saved or sent elsewhere).${why === undefined ? '' : ` ${why}`}`

/** The transcript row for a command that ran with secrets from the store. The engine adds the plugin name to a row. */
export const usedLine = (names: readonly string[]): string => `used ${names.join(', ')} from the secret store`

export const couldNotCheckReason = (names: readonly string[]): string =>
  `secret-steward: could not check whether this command exposes ${names.join(', ')}; approve only if it only passes the value to its own service.`

export const autoModeReason = (names: readonly string[]): string =>
  `secret-steward: this command runs ${names.join(', ')} through the secret helper, so auto mode cannot review it. Approve only if it should run.`

/** The answer to a tool call whose approval dialog was declined or dismissed (D24). */
export const DENIED_TEXT = 'The person did not approve this; nothing changed. Do not retry unless they ask.'

export const unknownSecret = (name: string): string => `No secret named ${name.slice(0, 64)}. Call list_secrets for the names.`

export const denyGrant = (name: string): string =>
  `secret-steward: the person did not allow ${name} in this folder. Do not retry. Tell them to run /secret grant ${name} if they want it.`

export const HELP = [
  '/secret add <BASE_NAME> <description>: add a secret; you choose how it is guarded and type the value into the helper\'s window',
  '/secret list: secrets usable here, grants and secrets from other folders',
  '/secret edit <NAME> <description>: change the description of a secret',
  '/secret set <NAME>: type a new value for a secret',
  '/secret level <NAME> open|session|always: how a secret is guarded (no prompt, once per session, always ask)',
  '/secret programs <NAME> <program>... | any: the only programs a secret may be used with',
  '/secret grant <NAME> [repo]: allow a secret in this folder (or in all worktrees of this repo)',
  '/secret revoke <NAME>: remove this folder\'s grants for a secret',
  '/secret rm <NAME>: delete a secret and its value',
  '/secret rules <NAME>: the usage rules of a secret',
  '/secret rule add <NAME> block|ask <text>: add a usage rule (block refuses a command that breaks it, ask stops it for you)',
  '/secret rule kind <NAME> <id> block|ask: change a rule between block and ask',
  '/secret rule rm <NAME> <id>: delete a rule',
  '/secret allow: let the last refused command run once, unchanged, for 10 minutes',
  '/secret log [n]: the last decisions (no values)',
].join('\n')

const bare = (reason: string): string => reason.replace(/^secret-steward: /, '')

type Causes = {
  names: readonly string[]
  leak?: { why?: string }
  rules: readonly RuleRef[]
  keychain: boolean
  couldNot?: 'leak' | 'rules' | 'both'
}

/** What was found, as sentences without the `secret-steward:` prefix: the leak sentence with its why, each rule that may be broken, the Keychain read, then what could not be checked. */
export function askCauses(i: Causes): string {
  const names = i.names.join(', ')
  const parts: string[] = []
  if (i.leak !== undefined) parts.push(leakSentence(i.names, i.leak.why))
  const may = i.rules.filter(r => r.unclear !== true)
  const unclear = i.rules.filter(r => r.unclear === true)
  if (may.length > 0) parts.push(ruleAskText(may, parts.length > 0))
  if (unclear.length > 0) parts.push(ruleUnclearText(unclear, parts.length > 0))
  if (i.keychain) parts.push(parts.length === 0 ? bare(keychainReason()) : 'It also reads the secret store directly (a Keychain read or a keychain dump).')
  if (i.couldNot === 'leak') parts.push(parts.length === 0 ? bare(couldNotCheckReason(i.names)) : `It could not check whether this command exposes ${names}.`)
  if (i.couldNot === 'rules') parts.push(parts.length === 0 ? bare(couldNotCheckRulesReason(i.names)) : `It could not check this command against the rules of ${names}.`)
  if (i.couldNot === 'both') {
    parts.push(
      parts.length === 0
        ? `could not check whether this command exposes ${names} or follows its rules; approve only if it only passes the value to its own service and follows them.`
        : `It could not check whether it exposes ${names} or follows its rules.`,
    )
  }
  return parts.join(' ')
}

/**
 * The ask reason from every danger that was found, most specific first. A failed check never replaces a finding. The prefix
 * appears once, the digest block last.
 */
export function composeAskReason(i: Causes & { digest?: string }): string {
  const text = `secret-steward: ${askCauses(i)}`
  return i.digest === undefined ? text : `${text}\n${i.digest}`
}

/** For the agent: scripts that could not be read, and what to do about it. */
export const unreadNote = (unread: readonly Unread[]): string =>
  `the rules check could not read what this command runs (${unread.map(u => `${u.name}: ${u.why}`).join('; ')}), so the person was asked. For a script you wrote yourself, use an ending such as .sh or .py and run it by its plain path. Ask the person before you rename or move any other script.`

/** The answer to a check whose approval dialog was dismissed (D31). The prefix tells the model who spoke. */
export const DISMISSED_TEXT =
  'secret-steward: the person dismissed the question about this command, so it did not run. Stop and wait for them; do not run it again or do the same thing another way.'

/**
 * What the judges found as plain lines for the helper's window (`warn`), shown beside the touch request of an `always` secret. The
 * helper shows at most 5 lines of 600 characters, 2000 in all, and says when it left some out. The rules come last, because there
 * can be eight and the digest must not be what is dropped; when they do not all fit, one line before the digest names every one.
 */
const WARNINGS_SHOWN = 5

export function warningLines(i: { names: readonly string[]; leak?: { why?: string }; rules: readonly RuleRef[]; couldNot?: 'leak' | 'rules' | 'both'; digest?: Digest }): string[] {
  const names = i.names.join(', ')
  const lines: string[] = []
  if (i.leak !== undefined) lines.push(`May expose ${names}: the value could be printed, saved or sent elsewhere.${i.leak.why === undefined ? '' : ` ${i.leak.why}`}`)
  if (i.couldNot === 'leak' || i.couldNot === 'both') lines.push(`Could not check whether this command exposes ${names}.`)
  if (i.couldNot === 'rules' || i.couldNot === 'both') lines.push(`Could not check this command against the rules of ${names}.`)
  if (i.rules.length > 1 && lines.length + (i.digest === undefined ? 0 : 2) + i.rules.length > WARNINGS_SHOWN) {
    const of = [...new Set(i.rules.map(r => r.name))].map(name => `${i.rules.filter(r => r.name === name).map(r => r.id).join(', ')} of ${name}`)
    lines.push(`Rules to look at: ${of.join('; ')}`)
  }
  if (i.digest !== undefined) lines.push(`Does (model summary, may be wrong): ${i.digest.does}`, `Risk (model summary, may be wrong): ${i.digest.risk}`)
  for (const r of i.rules) lines.push(r.unclear === true ? `Could not tell whether it follows ${ruleSentence(r)}` : `May break ${ruleSentence(r)}`)
  return lines
}
