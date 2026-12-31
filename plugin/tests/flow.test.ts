// The plugin against a fake helper: what reaches the helper, and what Claude and the person are told.
import type { On } from 'claude-code'
import { expect, test } from 'claude-code/testing'

import { HELPER, unwrapCommand } from '../hooks/lib/helper.js'
import { AWS, bash, check, compose, DOWN_MODES, expectThin, FAKE, GH, HINT, judge, MAIN, monitor, notes, ops, PAGE_URL, ROOT, say, secret, slash, start, tool, world, type World } from './world.js'

const USE = `gh api user # $${GH}`

/** A started session in a fresh world; `expectThin` holds at its end. */
function flow(name: string, seed: Parameters<typeof world>[1], work: ($: unknown, w: World) => Promise<void>): void {
  test(name, async ($, on: On) => {
    const w = world(on, seed)
    await start($)
    await work($, w)
    expectThin(w)
  })
}

// ---- a command ----

flow('a command that names a secret runs through the helper, whole, with one ticket each', {}, async ($, w) => {
  await bash($, USE)
  await bash($, USE)
  const [a, b] = w.bash.map(c => unwrapCommand(c)!)
  expect([a!.command, a!.names, a!.root]).toEqual([USE, [GH], ROOT])
  expect(a!.ticket === b!.ticket).toBe(false)
  expect(w.helper.asked).toEqual([])
  expect(w.logs.filter(l => l.startsWith('used '))).toEqual([`used ${GH} from the secret store`])
})

flow('a command that names no secret of the helper is left alone', {}, async ($, w) => {
  for (const c of ['ls', 'echo $NOT_OURS_a1b2c3']) await bash($, c)
  expect(w.bash).toEqual(['ls', 'echo $NOT_OURS_a1b2c3'])
})

flow('a secret of another folder is asked for in the window, and Claude learns what it is', {}, async ($, w) => {
  const use = `aws s3 ls # $${AWS}`
  w.helper.answer = { words: 'use the other account' }
  const no = await bash($, use)
  expect(no.deny).toContain(`did not allow ${AWS}`)
  expect(no.deny).toContain('use the other account')
  expect(w.bash).toEqual([])
  await bash($, use)
  expect(w.helper.asked.map(a => [a.op, a['by'], a['only']])).toEqual([['allow', 'agent', undefined], ['allow', 'agent', undefined]])
  expect(w.bash.length).toBe(1)
  expect(notes(w)).toContain(`${AWS} is now usable here. ${HINT} ${AWS}: AWS key`)
})

flow('with Monitor no secret is used', {}, async ($, w) => {
  expect((await monitor($, USE)).deny).toContain('Run it in Bash instead')
  await monitor($, 'tail -f x')
  expect(w.monitors).toEqual(['tail -f x'])
})

for (const mode of DOWN_MODES) {
  flow(`with a helper that is ${mode}, a command with a secret is refused and any other runs`, {}, async ($, w) => {
    w.helper.mode = mode
    expect((await bash($, USE)).deny).toContain('secret-steward setup')
    await bash($, 'ls')
    expect(w.bash).toEqual(['ls'])
    expect(await tool($, 'list_secrets')).toContain('secret-steward setup')
    for (const c of ['', 'list', 'checkers', `rm ${GH}`, 'add my_key for tests']) {
      const text = await slash($, c)
      expect([c, text]).toEqual([c, expect.stringContaining('Run `secret-steward setup` in a terminal')])
      expect([c, text.includes('the person')]).toEqual([c, false])
    }
    expect(await slash($, 'list', 'plugin')).toContain('ask the person to run')
    expect(await compose($)).toContain('secret-steward setup')
  })
}

flow('an old plugin and an old helper each name the side to update', {}, async ($, w) => {
  w.helper.protocol = 3
  expect((await bash($, USE)).deny).toContain('/reload-plugins')
  await say($)
  await say($)
  expect(w.logs.filter(l => l.includes('/reload-plugins')).length).toBe(1)
  w.helper.protocol = 1
  expect((await bash($, USE)).deny).toContain('secret-steward setup')
  expect(w.bash).toEqual([])
})

flow('the row of a used secret comes once in ten seconds, and not when the command was denied', {}, async ($, w) => {
  const used = () => w.logs.filter(l => l.startsWith('used ')).length
  w.bashDeny = 'no'
  await bash($, USE)
  expect(used()).toBe(0)
  w.bashDeny = undefined
  for (const [now, rows] of [[0, 1], [9_999, 1], [10_000, 2]] as const) {
    w.now = now
    await bash($, USE)
    expect([now, used()]).toEqual([now, rows])
  }
})

flow('after a move to another folder, commands and secrets are those of that folder', {}, async ($, w) => {
  await bash($, USE)
  w.root = '/elsewhere'
  await bash($, `aws s3 ls # $${AWS}`)
  expect(w.bash.map(c => unwrapCommand(c)!.root)).toEqual([ROOT, '/elsewhere'])
  expect(w.helper.asked).toEqual([])
})

flow('a helper that cannot list says why itself', {}, async ($, w) => {
  w.helper.listFails = 'The store cannot be read.'
  expect((await bash($, USE)).deny).toContain('The store cannot be read.')
  expect(await tool($, 'list_secrets')).toContain('The store cannot be read.')
  expect(await slash($, 'list')).toBe('secret-steward: The store cannot be read.')
  // One that became newer meanwhile may not know the request: then the side to update is named.
  w.helper.protocol = 3
  expect(await slash($, 'list')).toContain('Type /reload-plugins')
})

// ---- the guards ----

flow('the engine\'s own rules are asked about the command Claude wrote, and the stricter answer counts', {}, async ($, w) => {
  await bash($, USE)
  const wrapped = w.bash[0]!
  expect((await check($, wrapped)).decision).toBe('allow')
  expect(w.checked.slice(-2)).toEqual([wrapped, USE])
  w.engineOf = c => (c === USE ? 'deny' : 'allow')
  expect((await check($, wrapped)).decision).toBe('deny')
  w.engineOf = c => (c === USE ? 'ask' : 'allow')
  expect((await check($, wrapped)).decision).toBe('ask')
  // A question that fails is no yes.
  w.engineOf = c => {
    if (c === USE) throw new Error('no answer')
    return 'allow'
  }
  expect((await check($, wrapped)).decision).toBe('ask')
  w.engineOf = () => 'deny'
  expect((await check($, wrapped)).decision).toBe('deny')
})

flow('only the plugin runs the helper, and nobody reads its store by hand without a question', {}, async ($, w) => {
  await bash($, USE)
  const wrapped = w.bash[0]!
  const denied = [`'${HELPER}' call`, 'secret-steward run x', 'secret-steward log', 'secret-steward checker key jev', wrapped.replace(/[0-9a-f]{32}/g, 'a'.repeat(32)), wrapped.replace('gh api', 'gh  api')]
  for (const c of denied) expect([c, (await check($, c)).decision]).toEqual([c, 'deny'])
  for (const t of ['Bash', 'Monitor']) {
    expect((await check($, 'security find-generic-password -s x -w', t)).decision).toBe('ask')
    expect((await check($, 'secret-steward setup', t)).decision).toBe('deny')
  }
  expect((await check($, 'security list-keychains')).decision).toBe('allow')
})

flow('auto mode cannot review a wrapped command, so it goes to the person', {}, async ($, w) => {
  await bash($, USE)
  expect((await judge($, w.bash[0]!)).decision).toBe('ask')
  expect((await judge($, USE)).decision).toBe('allow')
})

flow('in the Claude Code that checks a command the plugin says and asks nothing', { env: { SECRET_STEWARD_CHECK: '1' } }, async ($, w) => {
  expect(await compose($)).toBe('')
  await say($)
  expect([w.tools, w.commands, w.helper.calls, w.logs]).toEqual([[], [], [], []])
  // Nor does it choose another helper.
  await bash($, USE)
  expect(w.runs.length > 0).toBe(true)
  // The variable does not turn a guard off.
  expect((await check($, 'secret-steward setup')).decision).toBe('deny')
})

// ---- what Claude is told ----

flow('the prompt names the secrets of this folder, and a change made elsewhere is told once', {}, async ($, w) => {
  const text = await compose($)
  expect(text).toContain(`- ${GH}: GitHub token for gh`)
  expect(text).not.toContain(AWS)
  w.helper.secrets = [{ ...w.helper.secrets[0]!, level: 'always' }, w.helper.secrets[1]!]
  w.appendFail = true
  await say($)
  w.appendFail = false
  await say($)
  await say($)
  expect(w.appended.length).toBe(1)
  expect(notes(w)).toContain('level: always ask')
})

flow('what Claude was not told, or was told differently, is noted before the command runs', {}, async ($, w) => {
  await bash($, USE)
  expect(notes(w)).toContain(`${GH} as it is now: GitHub token for gh`)
  w.helper.secrets = w.helper.secrets.map(s => ({ ...s, level: 'always' }))
  await bash($, USE)
  await bash($, USE)
  expect(w.appended.length).toBe(2)
  expect(JSON.stringify(w.appended.at(-1))).toContain(`${GH} changed:`)
})

flow('an update is not told where no person is', {}, async ($, w) => {
  await start($, false)
  w.helper.update = '9.0.0'
  await say($)
  expect(w.logs).toEqual([])
})

flow('a downloaded update is told to the person once', {}, async ($, w) => {
  w.helper.update = '9.0.0'
  await say($)
  await say($)
  expect(w.logs).toEqual(['9.0.0 is ready. Run in a terminal: secret-steward setup'])
})

// ---- the tools ----

flow('a new secret is one request; what the person chose comes back', {}, async ($, w) => {
  w.helper.picks = { level: 'always', rules: [2] }
  const text = await tool($, 'request_secret', { base_name: 'stripe_key', description: 'Stripe test key', level: 'open', programs: ['stripe'], rules: [{ kind: 'block', rule: 'no live mode' }, { kind: 'ask', rule: 'no refunds' }] })
  expect(text).toBe('Stored. Use it in Bash as $STRIPE_KEY_n3w0n3. You cannot read the value. Level: always ask. Programs: stripe. Rules kept: 2 (ask) "no refunds".')
  expect(w.helper.asked).toEqual([{ op: 'add', base: 'stripe_key', description: 'Stripe test key', home: ROOT, by: 'agent', level: 'open', programs: ['stripe'], rules: [{ kind: 'block', text: 'no live mode' }, { kind: 'ask', text: 'no refunds' }] }])
  expect(w.runs.at(-1)!.timeoutMs).toBe(10 * 60_000)
})

flow('what cannot be stored is refused before any window, and the helper says why', {}, async ($, w) => {
  const good = { base_name: 'A_KEY', description: 'a key' }
  for (const bad of [{ description: 3 }, { level: 'high' }, { programs: 'psql' }, { programs: [1] }, { rules: [{ kind: 'stop', rule: 'x' }] }, { rules: [{ kind: 'ask', rule: 3 }] }, { base_name: 3 }]) {
    expect((await tool($, 'request_secret', { ...good, ...bad })).startsWith('Stored')).toBe(false)
  }
  expect(ops(w)).toEqual([])
  const looks = 'The text looks like it holds a secret value.'
  const value = `x ${'a1'.repeat(20)}`
  for (const [bad, why] of [[{ description: '' }, 'The text is empty.'], [{ description: value }, looks], [{ rules: [{ kind: 'ask', rule: value }] }, looks], [{ programs: ['a b'] }, 'A program is a bare name']] as const) {
    expect(await tool($, 'request_secret', { ...good, ...bad })).toContain(why)
  }
  expect(await slash($, `describe ${GH} ${value}`)).toBe(`${looks} Nothing was changed.`)
  expect(await slash($, `rule add ${GH} ask ${value}`)).toBe(`${looks} Nothing was changed.`)
  expect(w.helper.asked).toEqual([])
  expect(w.appended).toEqual([])
})

flow('a no, with or without words, and no answer change nothing and tell Claude not to insist', {}, async ($, w) => {
  const before = JSON.stringify(w.helper.secrets)
  const calls: [string, object][] = [
    ['request_secret', { base_name: 'A_KEY', description: 'a key' }],
    ['update_secret', { name: GH, level: 'always' }],
    ['update_secret', { name: GH, new_value: true }],
    ['add_rule', { name: GH, kind: 'block', rule: 'no deletes' }],
    ['remove_secret', { name: GH }],
    ['request_grant', { name: AWS }],
  ]
  for (const [name, input] of calls) {
    w.helper.answer = { words: 'not now' }
    const no = await tool($, name, input)
    expect(no).toContain('not now')
    expect(no).toContain('Nothing was changed. Do not ask again unless they say so.')
    w.helper.answer = 'timeout'
    expect(await tool($, name, input)).toContain('Nobody answered')
  }
  expect(w.helper.asked.length).toBe(12)
  expect(JSON.stringify(w.helper.secrets)).toBe(before)
})

flow('each tool makes its change and says so', {}, async ($, w) => {
  expect(await tool($, 'update_secret', { name: GH, description: 'for gh only', new_value: true, level: 'session', programs: ['gh'] })).toBe(`updated ${GH} (description, value, level: once per session and programs: gh). ${HINT}`)
  expect(w.helper.asked.length).toBe(1)
  expect(await tool($, 'add_rule', { name: GH, kind: 'ask', rule: 'no deletes' })).toContain(`added ask rule 1 to ${GH}: no deletes`)
  expect(await tool($, 'request_grant', { name: GH })).toBe(`${GH} is already usable here.`)
  expect(await tool($, 'request_grant', { name: AWS })).toContain(`${AWS} is now usable here`)
  expect(await tool($, 'list_secrets')).toContain(`${AWS}: AWS key (usable here)`)
  expect(await tool($, 'remove_secret', { name: GH })).toContain(`removed ${GH}`)
  expect(await tool($, 'remove_secret', { name: GH })).toContain('No secret named')
})

flow('Claude cannot loosen a secret', { secrets: [secret(GH, 'd', { level: 'session', programs: ['gh'] })] }, async ($, w) => {
  expect(await tool($, 'update_secret', { name: GH, level: 'open' })).toContain('only the person')
  expect(await tool($, 'update_secret', { name: GH, programs: [] })).toContain('only the person')
  for (const c of [`level ${GH} no-prompt`, `programs ${GH} any`, `rule rm ${GH} 1`, 'allow-refused', 'run-once', 'checkers', 'checker key jev', 'checker trust x']) expect(await slash($, c, 'plugin')).toContain('only the person')
  expect(w.helper.asked).toEqual([])
})

// ---- /secret ----

flow('/secret opens the window, and /secret log only says where the log is', {}, async ($, w) => {
  expect(await slash($, '')).toBe('Your secrets are open in a window.')
  expect(await slash($, 'log')).toContain('secret-steward log')
  expect(ops(w)).toEqual(['window'])
})

flow('/secret page opens the page in this Mac\'s browser, and says the code comes from the Mac', {}, async ($, w) => {
  const said = await slash($, 'page')
  expect(w.opens).toEqual([['/usr/bin/open', PAGE_URL]])
  expect(said).toContain('open in your browser')
  expect(said).toContain('code')
  expect(said).not.toContain(PAGE_URL)
})

flow('/secret page in Rex opens it through Rex, and in this Mac\'s browser when Rex cannot', { env: { REX_BLOCK: 'block:1' } }, async ($, w) => {
  expect(await slash($, 'page')).toContain('the device Rex shows this terminal on')
  expect(w.opens).toEqual([['rex', 'open', PAGE_URL]])
  w.opens.length = 0
  w.openFails.push('rex')
  const said = await slash($, 'page')
  expect(w.opens).toEqual([['rex', 'open', PAGE_URL], ['/usr/bin/open', PAGE_URL]])
  expect(said).toContain("this Mac's browser")
  expect(said).toContain('Remote Control')
})

flow('/secret page opens no second tab while a paired one has the page; /secret page new does', {}, async ($, w) => {
  w.helper.pageWatched = true
  const said = await slash($, 'page')
  expect(w.opens).toEqual([])
  expect(said).toContain('already open')
  expect(said).toContain('/secret page new')
  expect(await slash($, 'page new')).toContain('open in your browser')
  expect(w.opens).toEqual([['/usr/bin/open', PAGE_URL]])
  expect(w.helper.calls.filter(c => c.op === 'page').map(c => c['new'])).toEqual([undefined, true])
})

flow('/secret page that cannot open anywhere says so, and tells no next step there', { env: { REX_BLOCK: 'block:1' } }, async ($, w) => {
  w.openFails.push('rex', '/usr/bin/open')
  const said = await slash($, 'page')
  expect(said).toContain('could not be opened')
  expect(said).not.toContain('Pair the tab')
  expect(said).not.toContain(PAGE_URL)
})

flow('each command of the person is one request, and Claude gets one note', {}, async ($, w) => {
  const commands: [string, object, string, string][] = [
    ['add my_key for tests', { op: 'add', base: 'my_key', by: 'person' }, 'Stored MY_KEY_n3w0n3', 'added $MY_KEY_n3w0n3'],
    [`level ${GH} always`, { op: 'edit', level: 'always' }, 'always ask', 'level: always ask'],
    [`level ${GH} no-prompt`, { op: 'edit', level: 'open' }, 'no prompt', 'level: no prompt'],
    [`programs ${GH} gh git`, { op: 'edit', programs: ['gh', 'git'] }, 'only with gh, git', 'programs: gh, git'],
    [`programs ${GH} any`, { op: 'edit', programs: [] }, 'any program', 'programs: any'],
    [`describe ${GH} other words`, { op: 'edit', description: 'other words' }, 'Updated the description', '(description)'],
    [`value ${GH}`, { op: 'edit', newValue: true }, 'Stored a new value', '(value)'],
    [`rule add ${GH} block no deletes`, { op: 'rule_add', kind: 'block', text: 'no deletes' }, 'Added a block rule', 'added block rule 1'],
    [`rule kind ${GH} 1 ask`, { op: 'rule_kind', id: 1, kind: 'ask' }, 'is now an ask rule', 'rule 1 of'],
    [`rule rm ${GH} 1`, { op: 'rule_remove', id: 1 }, 'Deleted rule 1', 'removed rule 1'],
    [`grant ${AWS} repo`, { op: 'allow', only: 'repo' }, `all worktrees of ${MAIN}`, 'is now usable here'],
    [`revoke ${AWS}`, { op: 'stop_allowing' }, 'no longer allowed', 'no longer usable'],
    [`rm ${GH}`, { op: 'remove' }, `Deleted ${GH}`, `removed ${GH}`],
  ]
  for (const [command, request, says, note] of commands) {
    const [asked, told] = [w.helper.asked.length, w.appended.length]
    expect([command, await slash($, command)]).toEqual([command, expect.stringContaining(says)])
    expect(w.helper.asked.length).toBe(asked + 1)
    expect(w.helper.asked.at(-1)).toMatchObject(request)
    expect(w.appended.length).toBe(told + 1)
    expect(JSON.stringify(w.appended.at(-1))).toContain(note)
  }
  expect(notes(w)).not.toContain(FAKE)
})

// What a timer started runs on later promises: let them all run.
const settle = async (): Promise<void> => {
  for (let i = 0; i < 50; i++) await Promise.resolve()
}

flow('after the person allows a refused command, Claude goes on by itself', {}, async ($, w) => {
  // The old names keep working (docs/questions.md).
  for (const name of ['allow-refused', 'run-once', 'allow']) {
    const [asked, submitted] = [w.helper.asked.length, w.submitted.length]
    expect(await slash($, name)).toContain('Allowed once')
    await settle()
    expect(w.helper.asked.at(-1)).toMatchObject({ op: 'run_once' })
    expect(w.helper.asked.length).toBe(asked + 1)
    expect(w.submitted.length).toBe(submitted + 1)
    expect(w.submitted.at(-1)!.text).toContain('Run it again exactly as it was')
  }
  expect(w.appended).toEqual([])
  // No new turn: Claude still gets the note, and waits for the person.
  w.submitFail = true
  expect(await slash($, 'allow-refused')).toContain('Allowed once')
  await settle()
  expect(JSON.stringify(w.appended.at(-1))).toContain('Run it again exactly as it was')
})

flow('a no to a command of the person tells Claude nothing', {}, async ($, w) => {
  for (const c of [`level ${GH} always`, `rm ${GH}`, `grant ${AWS}`, `rule add ${GH} ask x y`, 'allow-refused', 'checker key jev']) {
    w.helper.answer = 'declined'
    expect([c, await slash($, c)]).toEqual([c, 'Nothing changed: you kept it as it was.'])
  }
  expect(w.appended).toEqual([])
})

flow('what there is nothing to do about is said without a window', {}, async ($, w) => {
  expect(await slash($, `level ${GH} no-prompt`)).toContain('already at')
  expect(await slash($, `level ${GH}`)).toContain('To change it:')
  expect(await slash($, `rule rm ${GH} 4`)).toContain('has no rule 4')
  expect(await slash($, `describe ${GH} GitHub  token for gh`)).toBe(`${GH} already has that description.`)
  expect(await tool($, 'update_secret', { name: GH, description: ' GitHub token for gh ', level: 'open' })).toContain('Nothing to change')
  expect(await slash($, `grant ${GH}`)).toContain('already works in this folder')
  expect(await slash($, `grant ${GH}`)).toContain(`/secret grant ${GH} repo`)
  expect(await slash($, `revoke ${GH}`)).toContain('always works here')
  expect(await slash($, `revoke ${AWS}`)).toContain('nothing to stop')
  expect(await slash($, 'rm NOT_THERE_a1b2c3')).toContain('No secret named')
  expect(await slash($, 'list')).toContain(`${GH}: GitHub token for gh`)
  expect(await slash($, 'help')).toContain('/secret checkers')
  expect(w.helper.asked).toEqual([])
  expect(w.appended).toEqual([])
  // All worktrees is more than this folder. Once allowed, there is nothing left to allow.
  expect(await slash($, `grant ${GH} repo`)).toContain('is now allowed in all worktrees')
  expect(await slash($, `grant ${GH} repo`)).toContain('already allowed in all worktrees')
  expect(w.helper.asked.length).toBe(1)
})

flow('a command without its argument shows what is set and the whole commands that change it', { secrets: [secret(GH, 'for gh', { rules: [{ id: 2, kind: 'ask', text: 'no deletes' }] })] }, async ($, w) => {
  const described = await slash($, `describe ${GH}`)
  expect(described).toContain('for gh')
  expect(described).toContain(`/secret describe ${GH} <what it is for>`)
  for (const c of ['rule add', 'rule kind', 'rule rm', 'rules']) {
    const text = await slash($, `${c} ${GH}`)
    for (const part of ['rule 2 (ask): no deletes', `/secret rule add ${GH} block|ask <text>`, `/secret rule kind ${GH} 2 block`, `/secret rule rm ${GH} 2`]) expect([c, text]).toEqual([c, expect.stringContaining(part)])
  }
  await slash($, 'checker add mine /opt/check')
  for (const c of ['checker', 'checker key', 'checker add', 'checker add mine', 'checker trust', 'checker rm', 'checkers']) {
    const text = await slash($, c)
    for (const part of ['Jev: off', '/secret checker key jev', '/secret checker add <name> <path>', '/secret checker trust mine', '/secret checker rm mine']) expect([c, text]).toEqual([c, expect.stringContaining(part)])
  }
  expect(w.helper.asked.length).toBe(1)
})

type Drawn = { findAll: (q: object) => Promise<{ props: Record<string, unknown> }[]> }

flow('the list is drawn in colour, and the update stands under the last answer only', {}, async ($, w) => {
  const draw = (text: string) => ($ as { ui: { mount: (t: unknown) => Promise<Drawn> } }).ui.mount({ plugin: 'secret-steward', surface: 'terminal', component: 'CommandOutput', props: { command: 'secret', args: '', text, isErrored: false } })
  const tips = async (text: string) => (await (await draw(text)).findAll({ type: 'Text', text: '9.0.0 is ready' })).length > 0
  const list = await slash($, 'list')
  expect((await (await draw(list)).findAll({ type: 'Text', text: GH })).some(t => t.props['color'] === 'suggestion')).toBe(true)
  expect(await tips(list)).toBe(false)
  w.helper.update = '9.0.0'
  await slash($, 'list')
  expect([await tips(list), await tips('an older answer')]).toEqual([true, false])
})

flow('the checkers are shown and changed', {}, async ($, w) => {
  expect(await slash($, 'checkers')).toContain('Jev: off')
  // The checker is named: no command means one of them without saying so (D105).
  expect(await slash($, 'checker key')).toContain('/secret checker key jev')
  expect(await slash($, 'checker trust mine now')).toContain('usage:')
  expect(await slash($, 'checker key other')).toContain('/secret checker key jev')
  expect(await slash($, 'checker key jev')).toContain('Jev: settles the clear cases')
  expect(await slash($, 'checker add mine /opt/my check')).toContain('mine: /opt/my check, not trusted')
  expect(await slash($, 'checker trust mine')).toContain('trusted: it can stop and clear')
  expect(await slash($, 'checker rm mine')).not.toContain('mine')
  expect(ops(w)).toEqual(['checkers', 'checkers', 'jev_key', 'checker_add', 'checker_trust', 'checker_remove'])
})
