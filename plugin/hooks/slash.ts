// `/secret`: the person's command. The helper asks about every change in its own window.
import type { Delta } from './lib/changes.js'
import { HELP, parseCommand, showSetting } from './lib/command.js'
import { checkersOf, type Request } from './lib/helper.js'
import { listText } from './lib/list.js'
import { grantReaches, isUsable, type Who } from './lib/registry.js'
import { LEVEL_WORDS } from './lib/rules.js'
import { checkersText, LOG_TEXT, problemText, unknownSecret } from './lib/text.js'
import { type $, logQuietly, message } from './engine.js'
import { addSecret, allowHere, change, changeRule, type RuleChange } from './secrets.js'
import { call, currentWorkspace, failureText, listing } from './steward.js'
import { reminder, tell } from './told.js'

const ALLOWED_NOTE = 'the person let the last refused command run once, within 10 minutes. Run it again exactly as it was; any change to it, or to a script of it that was read, makes it refused again.'

/**
 * Starts Claude's next turn with this note, right after this command's answer. A command hook may not submit itself: the
 * engine would wait on the turn the hook holds. So it is framed as the plugin's message, not the person's. When no turn
 * starts, the note waits for the person instead.
 */
function goOn($: $, note: string): void {
  const fallBack = async (why: string): Promise<void> => {
    logQuietly($, `no new turn: ${why}`)
    await reminder($, note)
  }
  $.clock.after(0, () => {
    $.prompt.submit({ text: `secret-steward: ${note}` }).then(
      r => (r.drop === undefined ? undefined : fallBack(r.drop)),
      (error: unknown) => fallBack(message(error)),
    )
  })
}

// The last answer of `/secret`: the reminder of an update is drawn under it.
export let lastAnswer: string | undefined
const ONLY_PERSON = 'secret-steward: only the person can do this, by typing the command in the prompt. Claude cannot change, loosen or allow around a rule.'

/**
 * Opens the page where the person is (D144): through Rex, which forwards the port to the device that shows this terminal,
 * or in this Mac's browser, also when Rex cannot. The link is never printed: whoever holds it can see the questions,
 * though only a tab paired with a passkey can answer yes (D151). Undefined: it opened nowhere.
 */
async function openPage($: $, url: string): Promise<string | undefined> {
  const opens = async (argv: string[]): Promise<boolean> => {
    try {
      return (await $.process.run(argv, { timeoutMs: 40_000 })).exitCode === 0
    } catch {
      return false
    }
  }
  const inRex = (await $.env.get('REX_BLOCK')) !== undefined
  if (inRex && (await opens(['rex', 'open', url]))) return 'The page is open on the device Rex shows this terminal on.'
  if (!(await opens(['/usr/bin/open', url]))) return undefined
  return inRex
    ? "Rex could not open the page, so it is open in this Mac's browser. To have it on the device Rex shows this terminal on, turn on Remote Control in the Rex app on this Mac and run /secret page again."
    : 'The page is open in your browser.'
}

const PAGE_NEXT = 'Pair the tab with your passkey there: one Face ID or Touch ID, then questions a click can answer are a tap. The first time, the page offers to add a passkey: make it, then type the code the Mac window shows into the page and approve at the Mac with your finger or Mac password, in either order.'

/** `fromPerson`: the person pressed Enter on the command (D24). */
async function runSecretCommand($: $, args: string, fromPerson: boolean): Promise<string> {
  const cmd = parseCommand(args)
  const who: Who = fromPerson ? 'person' : 'agent'
  switch (cmd.kind) {
    case 'help':
      return HELP
    case 'error':
      return cmd.error
    case 'log':
      return LOG_TEXT
    case 'window': {
      if (!fromPerson) return HELP
      const a = await call($, { op: 'window' })
      return a.ok ? 'Your secrets are open in a window.' : failureText(a, who)
    }
    case 'page': {
      if (!fromPerson) return ONLY_PERSON
      const a = await call($, cmd.new ? { op: 'page', new: true } : { op: 'page' })
      if (!a.ok) return failureText(a, who)
      const place = a['place'] === 'page' ? 'Questions a click can answer are asked there first.' : 'Questions are still asked in the Mac window first: /secret place page asks on the page first.'
      if (a['watched'] === true) return `The page is already open in a paired tab, so no other was opened. /secret page new opens another, which pairs with one Face ID or Touch ID. ${place}`
      const url = typeof a['url'] === 'string' ? a['url'] : ''
      if (!url.startsWith('http://localhost:')) return 'The helper gave no link to its page.'
      const opened = await openPage($, url)
      if (opened === undefined) return 'The page could not be opened in a browser.'
      return `${opened} ${PAGE_NEXT} ${place}`
    }
    case 'page-forget': {
      if (!fromPerson) return ONLY_PERSON
      const r = await change($, { op: 'page_passkeys_remove' }, who)
      if (!r.ok) return r.text
      return r.answer['removed'] === true ? 'The page has no passkeys now: no tab can be paired until you add one again.' : 'The page had no passkeys: nothing changed.'
    }
    case 'place': {
      if (!fromPerson) return ONLY_PERSON
      if (cmd.place === undefined) return ['Where questions are asked first:', '  /secret place mac: every question in the Mac window', '  /secret place page: questions a click can answer on the page, in a tab paired with your passkey; the rest stay in the Mac window'].join('\n')
      const r = await change($, { op: 'place', place: cmd.place }, who)
      if (!r.ok) return r.text
      const now = r.answer['place'] === 'page' ? 'on the page first' : 'in the Mac window'
      return r.answer['changed'] === true ? `Questions are asked ${now} now.` : `Questions were asked ${now} already: nothing changed.`
    }
    case 'allow': {
      if (!fromPerson) return ONLY_PERSON
      const r = await change($, { op: 'run_once' }, who)
      if (!r.ok) return r.text
      // A turn of its own, so Claude goes on without a message from the person. It counts as theirs: they typed this.
      goOn($, ALLOWED_NOTE)
      return 'Allowed once, for 10 minutes. Claude runs that exact command again now.'
    }
    case 'checkers':
    case 'checker-key':
    case 'checker-add':
    case 'checker-trust':
    case 'checker-rm': {
      if (!fromPerson) return ONLY_PERSON
      const request: Request =
        cmd.kind === 'checkers' ? { op: 'checkers' }
        : cmd.kind === 'checker-key' ? { op: 'jev_key' }
        : cmd.kind === 'checker-add' ? { op: 'checker_add', name: cmd.name, path: cmd.path }
        : { op: cmd.kind === 'checker-trust' ? 'checker_trust' : 'checker_remove', name: cmd.name }
      const r = await change($, request, who)
      return r.ok ? checkersText(checkersOf(r.answer)) : r.text
    }
    case 'add': {
      const r = await addSecret($, cmd.base, cmd.description, who)
      const { stored } = r
      if (stored === undefined) return r.text
      return tell($, [], { kind: 'added', name: stored.name, description: stored.description }, `Stored ${stored.name}. Claude can use it as $${stored.name} in this folder.`, fromPerson)
    }
  }
  const l = await listing($)
  if (!l.ok) return problemText(l.problem, who)
  const ws = await currentWorkspace($)
  const unknown = (name: string) => unknownSecret(name, who)
  const done = (r: { ok: true } | { ok: false; text: string }, delta: Delta, text: string): Promise<string> | string => (r.ok ? tell($, l.secrets, delta, text, fromPerson) : r.text)
  if (cmd.kind === 'list') return listText(l, ws)
  if (cmd.kind === 'revoke') {
    const s = l.secrets.find(x => x.name === cmd.name)
    if (s === undefined) return unknown(cmd.name)
    const reach = l.grants.filter(g => g.name === cmd.name && grantReaches(g, ws))
    if (reach.length === 0) {
      return isUsable(s, l.grants, ws) ? `${s.name} was added in ${s.home}, so it always works here. To delete it: /secret rm ${s.name}` : `${s.name} is not allowed in this folder, so there is nothing to stop.`
    }
    const r = await change($, { op: 'stop_allowing', name: cmd.name, by: who, workspace: ws }, who)
    return done(r, { kind: 'revoked', name: cmd.name }, `${cmd.name} is no longer allowed in this folder.`)
  }
  // Loosening a rule or a secret is the person's alone (D29, D44): no other origin may do it. The helper asks them all the same.
  if (!fromPerson && (cmd.kind === 'rule-kind' || cmd.kind === 'rule-rm' || cmd.kind === 'level' || cmd.kind === 'programs')) return ONLY_PERSON
  const s = l.secrets.find(x => x.name === cmd.name)
  if (s === undefined) return unknown(cmd.name)
  switch (cmd.kind) {
    case 'show':
      return showSetting(s, cmd.what)
    case 'rule-add': {
      const r = await changeRule($, s, { op: 'add', kind: cmd.rule, text: cmd.text }, who)
      return r.ok ? done(r, r.delta, `Added a ${cmd.rule} rule to ${s.name}.`) : r.text
    }
    case 'rule-kind':
    case 'rule-rm': {
      const what: RuleChange = cmd.kind === 'rule-kind' ? { op: 'kind', id: cmd.id, kind: cmd.rule } : { op: 'rm', id: cmd.id }
      const r = await changeRule($, s, what, who)
      return !r.ok ? r.text : done(r, r.delta, cmd.kind === 'rule-kind' ? `Rule ${cmd.id} of ${s.name} is now ${cmd.rule === 'ask' ? 'an ask' : 'a block'} rule.` : `Deleted rule ${cmd.id} of ${s.name}.`)
    }
    case 'level': {
      if (cmd.level === s.level) return `${s.name} is already at "${LEVEL_WORDS[s.level]}".`
      const r = await change($, { op: 'edit', name: s.name, by: who, level: cmd.level }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, level: cmd.level }, `${s.name} is now at "${LEVEL_WORDS[cmd.level]}".`)
    }
    case 'programs': {
      if (cmd.programs.length === s.programs.length && cmd.programs.every(p => s.programs.includes(p))) return showSetting(s, 'programs')
      const r = await change($, { op: 'edit', name: s.name, by: who, programs: cmd.programs }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: false, programs: cmd.programs }, cmd.programs.length === 0 ? `${s.name} may be used with any program.` : `${s.name} may be used only with ${cmd.programs.join(', ')}.`)
    }
    case 'edit': {
      if (cmd.description === s.description) return `${s.name} already has that description.`
      const r = await change($, { op: 'edit', name: s.name, by: who, description: cmd.description }, who)
      return done(r, { kind: 'updated', name: s.name, description: true, value: false }, `Updated the description of ${s.name}.`)
    }
    case 'set': {
      const r = await change($, { op: 'edit', name: s.name, by: who, newValue: true }, who)
      return done(r, { kind: 'updated', name: s.name, description: false, value: true }, `Stored a new value for ${s.name}.`)
    }
    case 'grant': {
      const everywhere = l.grants.some(g => g.name === s.name && g.kind === 'repo' && g.key === ws.mainRoot)
      if (cmd.repo && everywhere) return `${s.name} is already allowed in all worktrees of ${ws.mainRoot}.`
      // All worktrees is more than this folder, so that one is asked for also when the secret works here.
      if (isUsable(s, l.grants, ws) && (!cmd.repo || ws.mainRoot === null)) {
        return `${s.name} already works in this folder, so there is nothing to allow.${ws.mainRoot === null || everywhere ? '' : ` To allow it in all worktrees of ${ws.mainRoot}: /secret grant ${s.name} repo`}`
      }
      const r = await allowHere($, s.name, who, cmd.repo ? 'repo' : undefined)
      if (!r.ok) return r.text
      return done(r, { kind: 'granted', name: s.name }, `${s.name} is now allowed in ${r.kind === 'repo' ? `all worktrees of ${ws.mainRoot}` : ws.root}.`)
    }
    case 'rm': {
      return done(await change($, { op: 'remove', name: s.name, by: who }, who), { kind: 'removed', name: s.name }, `Deleted ${s.name}.`)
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
