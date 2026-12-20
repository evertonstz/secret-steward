import { expect, test } from 'claude-code/testing'

import type { Rule, Secret } from '../hooks/lib/registry.js'
import { AWS, callsOf, callTool, check, drawnText, expectNoValue, FAKE, FAKE_NEW, GH, grantsOf, HINT, MAIN, mountOutput, notes, ROOT, say, secret, secretsOf, slash, slashFrom, START, textOf, TIP, tips, typeInto, typingCalls, world } from './world.js'

// ---- /secret ----

test('/secret add without a description answers an error and asks nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await slash($, 'add STRIPE_KEY')
  expect(r.text).toContain('description')
  expect(w.asks).toEqual([])
  expect(typingCalls(w)).toBe(0)
})

test('/secret add from the composer has no request dialog, only the level one, stores a person secret and appends one delta note', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await typeInto($, w, slash($, 'add STRIPE_KEY Stripe test key'))
  expect(w.asks.length).toBe(1)
  expect(w.asks[0]!.question).toMatch(/^When should STRIPE_KEY_[a-z0-9]{6} ask for your touch\?\n\nOnce per session: .*\nAlways ask: .*\nNo prompt: /)
  expect(w.asks[0]!.options).toEqual(["Don't add", 'Once per session (suggested)', 'Always ask', 'No prompt'])
  const stored = secretsOf(w).find(s => s.base === 'STRIPE_KEY')!
  expect(stored).toMatchObject({ by: 'person', level: 'session' })
  expect(callsOf(w, 'add')).toMatchObject([{ by: 'person', level: 'session' }])
  expect(r.text).toContain(stored.name)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).toContain(`added $${stored.name}: Stripe test key. ${HINT}`)
  expectNoValue(w, r)
})

test('/secret add from another origin asks first, like the agent tool', async ($, on) => {
  const w = world(on)
  w.askAnswer = "Don't add"
  await $.session.start(START)
  const before = secretsOf(w).length
  const r = await slashFrom($, 'add STRIPE_KEY Stripe test key', { kind: 'bridge' })
  expect(w.asks.length).toBe(1)
  expect(w.asks[0]!.options).toEqual(["Don't add", 'Type the value'])
  expect(w.asks[0]!.question).toContain('Claude asks: add the secret')
  expect(typingCalls(w)).toBe(0)
  expect(secretsOf(w).length).toBe(before)
  expect(r.text?.toLowerCase()).toContain('cancel')
  w.askAnswer = 'approve'
  await typeInto($, w, slashFrom($, 'add STRIPE_KEY Stripe test key', { kind: 'bridge' }))
  expect(secretsOf(w).some(s => s.base === 'STRIPE_KEY')).toBe(true)
})

test('/secret list shows usable secrets with their description and others by name and home only, and never asks', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await slash($, 'list')
  expect(r.text).toContain(GH)
  expect(r.text).toContain('GitHub token for gh')
  expect(r.text).toContain(AWS)
  expect(r.text).toContain('/elsewhere')
  expect(r.text).not.toContain('AWS key')
  expect(w.logs.join()).not.toContain(FAKE)
  expect(w.asks).toEqual([])
})

test('/secret describe asks, then rewrites the description and appends one delta note; deny changes nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = 'Keep the description'
  expect((await slash($, `describe ${GH} Read only token`)).text).toBe('Nothing changed: you kept it as it was.')
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('GitHub token for gh')
  expect(w.session.appended()).toEqual([])
  w.askAnswer = 'approve'
  const r = await slash($, `describe ${GH} Read only token`)
  expect(w.asks.length).toBe(2)
  expect(w.asks[1]!.question).toBe(`Change the description of ${GH}?\n\nNow: "GitHub token for gh"\nAfter: "Read only token"`)
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('Read only token')
  expect(r.text).toContain(GH)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).toContain(`updated ${GH} (description). ${HINT}`)
  expect((await slash($, `edit ${GH} ${'x'.repeat(161)}`)).text).toContain('limit')
  expect(w.asks.length).toBe(2)
})

test('/secret value asks, has the helper take the new value under the same name, and appends one delta note; deny opens no window', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = 'Keep the value'
  expect((await slash($, `value ${GH}`)).text).toBe('Nothing changed: you kept it as it was.')
  expect(typingCalls(w)).toBe(0)
  w.askAnswer = 'approve'
  const r = await typeInto($, w, slash($, `value ${GH}`), FAKE_NEW)
  expect(w.asks[1]!.question).toBe(`Type a new value for ${GH}?\n\nAfter: the value stored now is gone`)
  expect(w.helper.values.get(GH)).toBe(FAKE_NEW)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).toContain(`updated ${GH} (value). ${HINT}`)
  expectNoValue(w, r)
})

test('/secret grant and revoke confirm once each, change this workspace, and append one delta note each', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = "Don't allow"
  expect((await slash($, `grant ${AWS}`)).text).toBe('Nothing changed: you kept it as it was.')
  expect(grantsOf(w)).toEqual([])
  expect(w.session.appended()).toEqual([])
  w.askAnswer = 'approve'
  await slash($, `grant ${AWS}`)
  expect(w.asks.at(-1)!.options).toEqual(["Don't allow", 'Allow in this folder'])
  expect(w.asks.at(-1)!.question).toBe(`Allow ${AWS} in this folder?\n\nWhat it is: "AWS key"\nAdded in: /elsewhere\nThis folder: ${ROOT}`)
  expect(grantsOf(w)).toMatchObject([{ name: AWS, key: ROOT, kind: 'path' }])
  await slash($, `grant ${AWS} repo`)
  expect(w.asks.at(-1)!.options).toEqual(["Don't allow", 'Allow in all worktrees of this repo'])
  expect(grantsOf(w).map(g => g.kind).sort()).toEqual(['path', 'repo'])
  w.askAnswer = 'Keep it allowed'
  expect((await slash($, `revoke ${AWS}`)).text).toBe('Nothing changed: you kept it as it was.')
  expect(grantsOf(w).length).toBe(2)
  w.askAnswer = 'approve'
  await slash($, `revoke ${AWS}`)
  expect(w.asks.at(-1)!.options).toEqual(['Keep it allowed', 'Stop allowing it here'])
  expect(w.asks.at(-1)!.question).toBe(`Stop allowing ${AWS} here?\n\nWhere: ${ROOT} and every worktree of ${MAIN}\nAfter: Claude can no longer use it there`)
  expect(grantsOf(w)).toEqual([])
  const rows = notes(w)
  expect(rows.length).toBe(3)
  expect(rows[0]).toContain(`${AWS} is now usable here. ${HINT}`)
  expect(rows[2]).toContain(`${AWS} is no longer usable here unless it was added here. ${HINT}`)
})

test('/secret rm confirms, then deletes the Keychain item, the secret and its grants; deny deletes nothing', async ($, on) => {
  const w = world(on, { grants: [{ name: GH, key: '/x', kind: 'path', at: 1 }] })
  await $.session.start(START)
  w.askAnswer = 'Keep the secret'
  expect((await slash($, `rm ${GH}`)).text).toBe('Nothing changed: you kept it as it was.')
  expect(secretsOf(w).length).toBe(2)
  expect(callsOf(w, 'remove')).toEqual([])
  w.askAnswer = 'approve'
  const r = await slash($, `rm ${GH}`)
  expect(w.asks[1]!.question.startsWith(`Delete ${GH} and its value?`)).toBe(true)
  expect(callsOf(w, 'remove')).toEqual([{ op: 'remove', name: GH }])
  expect(secretsOf(w).map(s => s.name)).toEqual([AWS])
  expect(grantsOf(w)).toEqual([])
  expect(r.text).toContain(GH)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).toContain(`removed ${GH}. ${HINT}`)
  const asked = w.asks.length
  expect((await slash($, `rm ${GH}`)).text).toContain('No secret named')
  expect(w.asks.length).toBe(asked)
})

test('/secret rm keeps the secret when the helper refuses the delete', async ($, on) => {
  const w = world(on)
  w.helper.fail.remove = 'internal'
  await $.session.start(START)
  const r = await slash($, `rm ${GH}`)
  expect(r.text).toContain('Nothing was changed')
  expect(secretsOf(w).some(s => s.name === GH)).toBe(true)
  expect(w.helper.values.get(GH)).toBe(FAKE)
  expect(w.session.appended()).toEqual([])
})

test('/secret log shows the decisions and never a value, and never asks', async ($, on) => {
  const w = world(on)
  w.jevP = 0.995
  await $.session.start(START)
  await check($, `echo $${GH}`)
  const r = await slash($, 'log 5')
  expect(r.text).toContain(GH)
  expect(w.asks).toEqual([])
  expectNoValue(w, r)
})

test('/secret setup is no command: it answers the help, which does not name it', async ($, on) => {
  world(on)
  await $.session.start(START)
  const r = await slash($, 'setup')
  expect(r.text).toContain('/secret add')
  expect(r.text).toContain('/secret describe')
  expect(r.text).not.toContain('setup')
})

test('a change note carries only its delta, never the full list', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await slash($, `grant ${AWS}`)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).not.toContain(GH)
  expect(rows[0]).not.toContain('GitHub token')
  expect(rows[0]).not.toContain('AWS key')
  expectNoValue(w)
})

test('a secret that vanished while the helper waited for its value is not reported as updated', async ($, on) => {
  const w = world(on)
  let release!: () => void
  w.helper.typeGate = new Promise<void>(r => (release = r))
  await $.session.start(START)
  const pending = callTool($, 'update_secret', { name: GH, description: 'later', new_value: true })
  await w.clock.settle()
  w.helper.secrets = secretsOf(w).filter(s => s.name !== GH)
  release()
  const r = await pending
  expect(textOf(r)).toBe(`No secret named ${GH}. Call list_secrets for the names.`)
  expect(callsOf(w, 'edit')).toEqual([])
  expectNoValue(w, r)
})

test('a secret removed while a dialog was open: no description write, no grant row', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.onAsk = () => (w.helper.secrets = [])
  const update = await callTool($, 'update_secret', { name: GH, description: 'later' })
  expect(textOf(update)).toBe(`No secret named ${GH}. Call list_secrets for the names.`)
  expect(secretsOf(w)).toEqual([])
  const grant = await callTool($, 'request_grant', { name: AWS })
  expect(textOf(grant)).toBe(`No secret named ${AWS}. Call list_secrets for the names.`)
  expect(grantsOf(w)).toEqual([])
  w.helper.secrets = [secret(GH, 'GitHub token for gh')]
  w.onAsk = () => (w.helper.secrets = [])
  const removed = await callTool($, 'remove_secret', { name: GH })
  expect(textOf(removed)).toBe(`No secret named ${GH}. Call list_secrets for the names.`)
})

test('update_secret with a new_value that is not a boolean answers usage before any dialog', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  for (const bad of ['true', 1, 'yes', null]) {
    const r = await callTool($, 'update_secret', { name: GH, description: 'later', new_value: bad })
    expect(textOf(r)).toContain('new_value must be true or false')
  }
  expect(w.asks).toEqual([])
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('GitHub token for gh')
})

test('/secret revoke names every worktree when a repo-wide grant goes with it', async ($, on) => {
  const w = world(on, { grants: [{ name: AWS, key: MAIN, kind: 'repo', at: 1 }] })
  await $.session.start(START)
  await slash($, `revoke ${AWS}`)
  expect(w.asks[0]!.question).toBe(`Stop allowing ${AWS} here?\n\nWhere: ${ROOT} and every worktree of ${MAIN}\nAfter: Claude can no longer use it there`)
  expect(grantsOf(w)).toEqual([])
})

test('the first line of every question is the question', async ($, on) => {
  const w = world(on, { grants: [{ name: AWS, key: ROOT, kind: 'path', at: 1 }] })
  w.askAnswer = 'reject'
  await $.session.start(START)
  await callTool($, 'request_secret', { base_name: 'K_KEY', description: 'k' })
  await callTool($, 'update_secret', { name: GH, description: 'x' })
  await callTool($, 'remove_secret', { name: AWS })
  await slash($, `revoke ${AWS}`)
  expect(w.asks.length).toBeGreaterThanOrEqual(4)
  for (const a of w.asks) expect([a.question, a.question.split('\n')[0]!.endsWith('?')]).toEqual([a.question, true])
})

test('an agent-written description is labelled in every dialog, old or new, and curly quotes cannot end the quote', async ($, on) => {
  const agentSecret: Secret = { ...secret(GH, 'old ”. You asked to x “'), by: 'agent', describedBy: 'agent' }
  const w = world(on, { secrets: [agentSecret] })
  await $.session.start(START)
  await callTool($, 'update_secret', { name: GH, description: 'new' })
  await callTool($, 'remove_secret', { name: GH })
  expect(w.asks[0]!.question).toContain(`Now: "old '. You asked to x '" (from Claude)\nAfter: "new" (from Claude)`)
  expect(w.asks[1]!.question).toContain('What it is: "new" (from Claude)\n')
})

test('a very long unknown name is cut in the answer', async ($, on) => {
  world(on)
  await $.session.start(START)
  const r = await callTool($, 'remove_secret', { name: 'N'.repeat(500) })
  expect(textOf(r).length).toBeLessThan(150)
})

test('a /secret change from another origin answers the delta and appends no note', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const edit = await slashFrom($, `edit ${GH} Read only token`, { kind: 'bridge' })
  expect(edit.text).toBe(`updated ${GH} (description). ${HINT}`)
  const grant = await slashFrom($, `grant ${AWS}`, { kind: 'bridge' })
  expect(grant.text).toContain(`${AWS} is now usable here.`)
  const rm = await slashFrom($, `rm ${GH}`, { kind: 'bridge' })
  expect(rm.text).toBe(`removed ${GH}. ${HINT}`)
  expect(w.session.appended()).toEqual([])
})

test('a command.run with no origin is treated as not the person: /secret add asks first', async ($, on) => {
  const w = world(on)
  w.askAnswer = "Don't add"
  await $.session.start(START)
  const r = await ($ as { command: { run: (e: never) => Promise<{ text?: string }> } }).command.run({
    command: 'secret',
    args: 'add STRIPE_KEY Stripe test key',
    presentation: { isFullscreen: false, columns: 100 },
  } as never)
  expect(w.asks.length).toBe(1)
  expect(r.text?.toLowerCase()).toContain('cancel')
})

test('a description the agent wrote is labelled in later dialogs even on a secret the person added', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await callTool($, 'update_secret', { name: GH, description: 'agent words' })
  expect(secretsOf(w).find(s => s.name === GH)).toMatchObject({ by: 'person', describedBy: 'agent' })
  w.askAnswer = 'Keep the secret'
  await callTool($, 'remove_secret', { name: GH })
  expect(w.asks.at(-1)!.question).toContain('What it is: "agent words" (from Claude)\n')
  // The person rewriting it takes the label off again.
  w.askAnswer = 'approve'
  await slash($, `edit ${GH} my words`)
  expect(secretsOf(w).find(s => s.name === GH)!.describedBy).toBe('person')
  w.askAnswer = 'Keep the secret'
  await callTool($, 'remove_secret', { name: GH })
  expect(w.asks.at(-1)!.question).toContain('What it is: "my words"\n')
})

// ---- the colours of /secret list ----

test('the colours of /secret list: every word of the answer is drawn, and levels and rule kinds differ in colour', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const rule = (id: number, kind: Rule['kind'], text: string): Rule => ({ id, kind, text, by: 'person', at: 0 })
  w.helper.secrets = [
    { ...secret(GH, 'GitHub token (level: x)', ROOT), level: 'open', rules: [rule(1, 'ask', 'pushes need my OK'), rule(2, 'block', 'never main: ever')] },
    { ...secret(AWS, 'AWS key', '/elsewhere'), level: 'always' },
  ]
  const text = (await slash($, 'list')).text as string
  for (const prefix of ['', 'secret-steward: ']) {
    const ui = await mountOutput($, prefix + text)
    const drawn = await drawnText(ui)
    const words = (await ui.findAll({ type: 'Text' })).map(t => t.text ?? '').join(' ')
    for (const word of text.split(/\s+/)) expect(words).toContain(word)
    expect(drawn).not.toContain('"type":"engine"')
    expect(drawn).toMatch(/"color":"suggestion"[^{}]*\}[^{}]*GH_TOKEN/)
    expect(drawn).toContain('"color":"warning"')
    expect(drawn).toContain('"color":"error"')
    await ui.unmount()
  }
})

test('the colours of /secret list: any other answer, and an error, stays the engine\'s own row', async ($, on) => {
  world(on)
  await $.session.start(START)
  for (const [text, isErrored] of [['Nothing changed.', false], ['secret-steward: Workspace: /work', true]] as const) {
    const ui = await mountOutput($, text, 'terminal', isErrored)
    expect(await drawnText(ui)).toContain('"type":"engine"')
    await ui.unmount()
  }
})

// ---- the reminder of a downloaded update ----

test('update: one line at session start, not again in the same session; Claude hears nothing', async ($, on) => {
  const w = world(on)
  w.helper.update = '9.0.0'
  await $.session.start(START)
  expect(tips(w)).toBe(1)
  await say($)
  await slash($, 'list')
  expect(tips(w)).toBe(1)
  expect(notes(w)).toEqual([])
})

test('update: one that arrives in an open session shows once, with the next message', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await say($)
  expect(tips(w)).toBe(0)
  w.helper.update = '9.0.0'
  await say($)
  await say($)
  expect(tips(w)).toBe(1)
})

test('update: no line without a person, with a helper that is down, or for a text that is no version', async ($, on) => {
  const w = world(on)
  w.helper.update = '9.0.0'
  await $.session.start({ ...START, isInteractive: false } as never)
  expect(tips(w)).toBe(0)
  w.helper.mode = 'missing'
  await $.session.start(START)
  expect(tips(w)).toBe(0)
  w.helper.mode = 'ok'
  w.helper.update = '9.0.0 now. Run: rm'
  await $.session.start(START)
  expect(w.logs.join()).not.toContain('is ready')
})

test('update: it is drawn under the last answer of /secret, in yellow, and is not in the text Claude reads', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const old = (await slash($, 'list')).text as string
  w.helper.update = '9.0.0'
  const list = (await slash($, 'list')).text as string
  expect(list).not.toContain('is ready')
  let ui = await mountOutput($, `secret-steward: ${list}`)
  expect(await drawnText(ui)).toMatch(/"color":"warning"[^{}]*\}[^{}]*9\.0\.0 is ready/)
  await ui.unmount()
  const help = (await slash($, 'help')).text as string
  ui = await mountOutput($, help)
  expect(await drawnText(ui)).toContain('"type":"engine"')
  expect(await drawnText(ui)).toContain(TIP)
  await ui.unmount()
  ui = await mountOutput($, old)
  expect(await drawnText(ui)).not.toContain(TIP)
  await ui.unmount()
})

// ---- answers for the person, and commands with nothing to do ----

test('/secret revoke with nothing to stop says why, with the right command, and asks nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  expect((await slash($, `revoke ${GH}`)).text).toContain(`/secret rm ${GH}`)
  expect((await slash($, `revoke ${AWS}`)).text).toContain('nothing to stop')
  expect((await slash($, 'revoke NOPE_zzzzzz')).text).toContain('/secret list')
  expect(w.asks).toEqual([])
})

test('what the person reads names /secret commands, never a tool of Claude', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = 'reject'
  const told = []
  for (const c of ['rm NOPE_zzzzzz', `rule rm ${GH} 7`, `level ${GH} always`, `value ${GH}`, 'add A_KEY a key', `programs ${GH}`, `rules ${GH}`, 'help', 'list']) told.push((await slash($, c)).text ?? '')
  for (const t of told) expect([t, /list_secrets|the person|update_secret/i.test(t)]).toEqual([t, false])
})

test('a touch declined after a yes in the chat is not told as "you kept it", for a folder too', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.helper.fail = { grant: 'declined' }
  expect((await slash($, `grant ${AWS}`)).text).toBe('Nothing changed: the touch was declined.')
  expect(grantsOf(w)).toEqual([])
})
