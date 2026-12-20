// `/secret`: the person's command.
import type { Delta } from './lib/changes.js'
import { HELP, parseCommand, showSetting } from './lib/command.js'
import { checkDescription } from './lib/describe.js'
import { revokeDialog, type Who } from './lib/dialogs.js'
import { listText } from './lib/list.js'
import { logLine } from './lib/log.js'
import { grantReaches, isUsable } from './lib/registry.js'
import { LEVEL_WORDS, ruleLines } from './lib/rules.js'
import { DENIED_TEXT, KEPT_TEXT, NO_TOUCH_TEXT, unknownSecret } from './lib/text.js'
import { allowLast } from './check.js'
import { type $, readLog, record } from './engine.js'
import { addSecret, askGrant, type Changed, changeRule, changeSecret, confirm, failed, refusedAs, removeSecret, type RuleChange } from './secrets.js'
import { call, currentWorkspace, failureText, listing, windowMs } from './steward.js'
import { tell } from './told.js'

// The last answer of `/secret`: the reminder of an update is drawn under it.
export let lastAnswer: string | undefined
const ONLY_PERSON = 'secret-steward: only the person can do this, by typing the command in the prompt. Claude cannot change, loosen or allow around a rule.'

/** `fromPerson`: the person pressed Enter on the command (D24). Their `add` needs no request dialog (the level is still asked); every other change confirms. */
async function runSecretCommand($: $, args: string, fromPerson: boolean): Promise<string> {
  const cmd = parseCommand(args)
  const who: Who = fromPerson ? 'person' : 'agent'
  switch (cmd.kind) {
    case 'help':
      return HELP
    case 'error':
      return cmd.error
    case 'allow':
      return fromPerson ? allowLast($) : ONLY_PERSON
    case 'log': {
      const log = await readLog($)
      return log.slice(-cmd.n).map(logLine).join('\n') || 'The log is empty.'
    }
    case 'add': {
      const r = await addSecret($, cmd.base, cmd.description, who)
      if (!r.stored) return r.text
      return tell($, [], { kind: 'added', name: r.name as string, description: cmd.description.trim() }, `Stored ${r.name}. Claude can use it as $${r.name} in this folder.`, fromPerson)
    }
  }
  const l = await listing($)
  if (!l.ok) return l.text
  const ws = await currentWorkspace($)
  const unknown = (name: string) => unknownSecret(name, who)
  const kept = fromPerson ? KEPT_TEXT : DENIED_TEXT
  const done = (r: Changed, delta: Delta, text: string): Promise<string> | string => {
    if (!r.ok) return r.text
    return tell($, l.secrets, delta, text, fromPerson)
  }
  if (cmd.kind === 'list') return listText(l, ws)
  if (cmd.kind === 'revoke') {
    const s = l.secrets.find(x => x.name === cmd.name)
    if (s === undefined) return unknown(cmd.name)
    const reach = l.grants.filter(g => g.name === cmd.name && grantReaches(g, ws))
    if (reach.length === 0) {
      return isUsable(s, l.grants, ws) ? `${s.name} was added in ${s.home}, so it always works here. To delete it: /secret rm ${s.name}` : `${s.name} is not allowed in this folder, so there is nothing to stop.`
    }
    const wide = reach.find(g => g.kind === 'repo')
    const dialog = revokeDialog({ name: cmd.name, root: ws.root, who, repo: wide?.key })
    if ((await confirm($, dialog, { kind: 'grant', names: [cmd.name], outcome: 'revoke-', why: who })) === undefined) return kept
    const a = await call($, { op: 'revoke', name: cmd.name, workspace: ws }, windowMs())
    if (!a.ok) {
      await record($, { kind: 'grant', names: [cmd.name], outcome: refusedAs(a), why: who })
      const r = failed(a, cmd.name, who)
      return r.ok ? kept : r.text
    }
    await record($, { kind: 'grant', names: [cmd.name], outcome: 'revoked', why: who })
    return tell($, l.secrets, { kind: 'revoked', name: cmd.name }, `${cmd.name} is no longer allowed in this folder.`, fromPerson)
  }
  // Loosening a rule or a secret is the person's alone (D29, D44): no other origin may do it, and the person confirms.
  if (!fromPerson && (cmd.kind === 'rule-kind' || cmd.kind === 'rule-rm' || cmd.kind === 'level' || cmd.kind === 'programs')) return ONLY_PERSON
  const s = l.secrets.find(x => x.name === cmd.name)
  if (s === undefined) return unknown(cmd.name)
  switch (cmd.kind) {
    case 'show':
      return showSetting(s, cmd.what)
    case 'rules': {
      const lines = ruleLines(s, '')
      return lines.length === 0 ? `${s.name} has no rules. To add one: /secret rule add ${s.name} block|ask <text>` : [`Rules of ${s.name}:`, ...lines].join('\n')
    }
    case 'rule-add': {
      // The person's own command needs no dialog; one that came from elsewhere asks like the tool does.
      const r = await changeRule($, s, { op: 'add', kind: cmd.rule, text: cmd.text }, who, !fromPerson)
      return done(r, r.delta as Delta, `Added a ${cmd.rule} rule to ${s.name}.`)
    }
    case 'rule-kind':
    case 'rule-rm': {
      const change: RuleChange = cmd.kind === 'rule-kind' ? { op: 'kind', id: cmd.id, kind: cmd.rule } : { op: 'rm', id: cmd.id }
      const r = await changeRule($, s, change, who, true)
      return done(r, r.delta as Delta, cmd.kind === 'rule-kind' ? `Rule ${cmd.id} of ${s.name} is now ${cmd.rule === 'ask' ? 'an ask' : 'a block'} rule.` : `Deleted rule ${cmd.id} of ${s.name}.`)
    }
    case 'level': {
      if (cmd.level === s.level) return `${s.name} is already at "${LEVEL_WORDS[s.level]}".`
      const r = await changeSecret($, s, { value: false, level: cmd.level }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, level: cmd.level }, `${s.name} is now at "${LEVEL_WORDS[cmd.level]}".`)
    }
    case 'programs': {
      if (cmd.programs.length === s.programs.length && cmd.programs.every(p => s.programs.includes(p))) return showSetting(s, 'programs')
      const r = await changeSecret($, s, { value: false, programs: cmd.programs }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, programs: cmd.programs }, cmd.programs.length === 0 ? `${s.name} may be used with any program.` : `${s.name} may be used only with ${cmd.programs.join(', ')}.`)
    }
    case 'edit': {
      const checked = checkDescription(cmd.description)
      if ('error' in checked) return checked.error
      const r = await changeSecret($, s, { description: checked.text, value: false }, who)
      return done(r, { kind: 'updated', name: s.name, description: true, value: false }, `Updated the description of ${s.name}.`)
    }
    case 'set': {
      const r = await changeSecret($, s, { value: true }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: true }, `Stored a new value for ${s.name}.`)
    }
    case 'grant': {
      const repo = cmd.repo && ws.mainRoot !== null
      const r = await askGrant($, s, who, repo ? 'repo' : 'path')
      if (r.answer === 'gone') return unknown(s.name)
      if (r.answer === 'failed') return r.text
      if (r.answer === 'no-touch' && fromPerson) return NO_TOUCH_TEXT
      if (r.answer !== 'approved') return kept
      return tell($, l.secrets, { kind: 'granted', name: s.name }, `${s.name} is now allowed in ${repo ? `all worktrees of ${ws.mainRoot}` : ws.root}.`, fromPerson)
    }
    case 'rm': {
      return done(await removeSecret($, s, who), { kind: 'removed', name: s.name }, `Deleted ${s.name}.`)
    }
  }
}

export function resetSlash(): void {
  lastAnswer = undefined
}

export async function answerCommand($: $, args: string, fromPerson: boolean): Promise<string> {
  lastAnswer = await runSecretCommand($, args, fromPerson)
  return lastAnswer
}
