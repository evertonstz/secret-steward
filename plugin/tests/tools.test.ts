import { expect, test } from 'claude-code/testing'

import { AWS, bashCall, callsOf, callTool, DENIED, expectNoValue, FAKE, FAKE_NEW, GH, grantsOf, HINT, logOf, MAIN, notes, request, ROOT, secretsOf, START, textOf, typeInto, typingCalls, world } from './world.js'

test('list_secrets lists usable and not usable secrets with the grant hint, asks nothing and shows no value', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await callTool($, 'list_secrets')
  expect(typeof r.result).toBe('string')
  expect(textOf(r)).toBe(
    `${GH}: GitHub token for gh (usable here)\n  level: no prompt\n${AWS}: AWS key (not usable here; added in /elsewhere; call request_grant to use it)\n  level: no prompt`,
  )
  expect(w.asks).toEqual([])
  expect(typingCalls(w)).toBe(0)
  expectNoValue(w, r)
})

test('list_secrets on an empty store says so', async ($, on) => {
  const w = world(on, { secrets: [] })
  await $.session.start(START)
  expect(textOf(await callTool($, 'list_secrets'))).toBe('No secrets are stored yet.')
  expect(w.asks).toEqual([])
})

test('request_secret asks first, the safe option first; "Don\'t add" opens no pane and stores nothing', async ($, on) => {
  const w = world(on)
  w.askAnswer = "Don't add"
  await $.session.start(START)
  const before = secretsOf(w).length
  const r = await request($, { base_name: 'stripe_key', description: 'Stripe test key for the billing service' })
  expect(w.asks.length).toBe(1)
  expect(w.asks[0]!.options).toEqual(["Don't add", 'Type the value'])
  expect(w.asks[0]!.question).toMatch(/^Claude asks for a new secret: STRIPE_KEY_[a-z0-9]{6}\n\nWhat it is: "Stripe test key for the billing service"\nOnly with: any program\n\nClaude wrote all of this\. Type its value now\?$/)
  expect(typingCalls(w)).toBe(0)
  expect(secretsOf(w).length).toBe(before)
  expect(textOf(r).toLowerCase()).toContain('cancel')
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'request', outcome: 'denied', why: 'agent' })
  expectNoValue(w, r)
})

test('request_secret: approving asks the level, has the helper take the value and answers the name', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await typeInto($, w, request($, { base_name: 'stripe_key', description: 'Stripe test key for the billing service' }))
  expect(r.deny).toBeUndefined()
  expect(typeof r.result).toBe('string')
  const stored = secretsOf(w).find(s => s.base === 'STRIPE_KEY')!
  expect(stored).toMatchObject({ by: 'agent', home: ROOT, description: 'Stripe test key for the billing service' })
  expect(stored.name).toMatch(/^STRIPE_KEY_[a-z0-9]{6}$/)
  expect(textOf(r)).toContain(stored.name)
  // The request, then the level: Claude's request is asked first, the level whoever creates the secret.
  expect(w.asks.length).toBe(2)
  expect(w.asks[1]!.options).toEqual(["Don't add", 'Once per session (suggested)', 'Always ask', 'No prompt'])
  expect(stored).toMatchObject({ level: 'session', programs: [], rules: [] })
  expect(callsOf(w, 'add')).toMatchObject([{ name: stored.name, by: 'agent', level: 'session', timeoutSec: 300 }])
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'request', outcome: 'stored', why: 'agent' })
  expectNoValue(w, r)
})

test('request_secret: a dismissed dialog stores nothing and opens no pane', async ($, on) => {
  const w = world(on)
  w.askAnswer = 'reject'
  await $.session.start(START)
  const before = secretsOf(w).length
  const r = await request($, { base_name: 'STRIPE_KEY', description: 'Stripe test key' })
  expect(secretsOf(w).length).toBe(before)
  expect(typingCalls(w)).toBe(0)
  expect(textOf(r).toLowerCase()).toContain('cancel')
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'request', outcome: 'dismissed' })
})

test('request_secret: a helper window that cannot be shown stores nothing and the answer names /secret add', async ($, on) => {
  const w = world(on)
  w.helper.typing = 'unavailable'
  await $.session.start(START)
  const before = secretsOf(w).length
  const r = await request($, { base_name: 'OPENAI_API_KEY', description: 'OpenAI key for listing models' })
  expect(textOf(r)).toContain('/secret add OPENAI_API_KEY OpenAI key for listing models')
  expect(secretsOf(w).length).toBe(before)
  expectNoValue(w, r)
})

test('request_secret: a person who declines or lets the window time out stores nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.helper.typing = 'declined'
  expect(textOf(await request($, { base_name: 'A_KEY', description: 'a' })).toLowerCase()).toContain('cancel')
  w.helper.typing = 'timeout'
  expect(textOf(await request($, { base_name: 'A_KEY', description: 'a' }))).toContain('did not answer')
  expect(secretsOf(w).some(s => s.base === 'A_KEY')).toBe(false)
  expect(logOf(w).filter(l => l.kind === 'request').map(l => l.outcome)).toEqual(['denied', 'timeout'])
})

test('request_secret: a bad description or base name is refused before any dialog', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  for (const input of [
    { base_name: 'STRIPE_KEY', description: '' },
    { base_name: 'STRIPE_KEY', description: 'x'.repeat(161) },
    { base_name: 'STRIPE_KEY', description: `the key is ghp_${'a1B2'.repeat(9)}` },
    { base_name: '1 bad name', description: 'fine' },
    { base_name: 'STRIPE_KEY' },
  ]) {
    const r = await request($, input)
    expect(r.deny).toBeUndefined()
    expect(textOf(r).length).toBeGreaterThan(0)
  }
  expect(w.asks).toEqual([])
  expect(typingCalls(w)).toBe(0)
})

test('update_secret with a description only: the dialog, the store, the delta, no pane', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await callTool($, 'update_secret', { name: GH, description: 'GitHub token, read only' })
  expect(w.asks[0]!.options).toEqual([`Keep ${GH} as is`, `Change ${GH}, keep level no prompt`, `Change ${GH}, level once per session`, `Change ${GH}, level always ask`])
  expect(w.asks[0]!.question).toBe(`Claude asks to change ${GH} (home ${ROOT}): description "GitHub token for gh" -> "GitHub token, read only" (from Claude); the level is no prompt: keep it or change it. Go ahead?`)
  expect(callsOf(w, 'edit')).toEqual([{ op: 'edit', name: GH, by: 'agent', description: 'GitHub token, read only' }])
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('GitHub token, read only')
  expect(typeof r.result).toBe('string')
  expect(textOf(r)).toBe(`updated ${GH} (description). ${HINT}`)
  expect(typingCalls(w)).toBe(0)
  expect(w.session.appended()).toEqual([])
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'update', names: [GH], outcome: 'approved', why: 'agent' })
  expectNoValue(w, r)
})

test('update_secret denied or dismissed changes nothing; a bad description is refused before any dialog', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = `Keep ${GH} as is`
  expect(textOf(await callTool($, 'update_secret', { name: GH, description: 'other' }))).toBe(DENIED)
  w.askAnswer = 'reject'
  expect(textOf(await callTool($, 'update_secret', { name: GH, description: 'other' }))).toBe(DENIED)
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('GitHub token for gh')
  expect(logOf(w).filter(l => l.kind === 'update').map(l => l.outcome)).toEqual(['denied', 'dismissed'])
  const asked = w.asks.length
  w.askAnswer = 'approve'
  const bad = await callTool($, 'update_secret', { name: GH, description: 'x'.repeat(161) })
  expect(textOf(bad)).toContain('limit')
  expect(w.asks.length).toBe(asked)
  expect(textOf(await callTool($, 'update_secret', { name: GH }))).toContain('new_value')
  expect(w.asks.length).toBe(asked)
})

test('update_secret with new_value: the helper takes the value under the same name, after one dialog that also offers the level', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await typeInto($, w, callTool($, 'update_secret', { name: GH, new_value: true }), FAKE_NEW)
  expect(w.asks[0]!.question).toBe(`Claude asks to change ${GH} (home ${ROOT}): the value will be replaced, you type the new one; the level is no prompt: keep it or change it. Go ahead?`)
  expect(w.asks[0]!.options).toEqual([`Keep ${GH} as is`, `Change ${GH}, keep level no prompt`, `Change ${GH}, level once per session`, `Change ${GH}, level always ask`])
  expect(callsOf(w, 'set_value')).toMatchObject([{ name: GH, by: 'agent', timeoutSec: 300 }])
  expect(callsOf(w, 'edit')).toEqual([])
  expect(textOf(r)).toBe(`updated ${GH} (value). ${HINT}`)
  expect(w.helper.values.get(GH)).toBe(FAKE_NEW)
  expectNoValue(w, r)
})

test('update_secret with both: a window nobody answers leaves the description unchanged too', async ($, on) => {
  const w = world(on)
  w.helper.typing = 'timeout'
  await $.session.start(START)
  const r = await callTool($, 'update_secret', { name: GH, description: 'a new description', new_value: true })
  expect(w.asks[0]!.question).toContain('description "GitHub token for gh" -> "a new description" (from Claude); the value will be replaced')
  expect(callsOf(w, 'set_value').length).toBe(1)
  expect(textOf(r)).toContain('did not answer')
  expect(secretsOf(w).find(s => s.name === GH)!.description).toBe('GitHub token for gh')
  expect(callsOf(w, 'edit')).toEqual([])
  expect(w.helper.values.get(GH)).toBe(FAKE)
})

test('update_secret, remove_secret and request_grant on an unknown name point at list_secrets and ask nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  for (const [name, input] of [
    ['update_secret', { name: 'NOPE_zzzzzz', description: 'x' }],
    ['remove_secret', { name: 'NOPE_zzzzzz' }],
    ['request_grant', { name: 'NOPE_zzzzzz' }],
  ] as const) {
    expect(textOf(await callTool($, name, input))).toBe('No secret named NOPE_zzzzzz. Call list_secrets for the names.')
  }
  expect(w.asks).toEqual([])
  expect(typingCalls(w)).toBe(0)
})

test('remove_secret approved deletes the secret in the helper, the secret and its grants, and answers the delta', async ($, on) => {
  const w = world(on, { grants: [{ name: GH, key: '/x', kind: 'path', at: 1 }] })
  await $.session.start(START)
  const r = await callTool($, 'remove_secret', { name: GH })
  expect(w.asks[0]!.options).toEqual([`Keep ${GH}`, `Delete ${GH}`])
  expect(w.asks[0]!.question).toBe(`Claude asks to delete ${GH} ("GitHub token for gh"). Its value is deleted from the helper's store and cannot be recovered. Go ahead?`)
  expect(callsOf(w, 'remove')).toEqual([{ op: 'remove', name: GH }])
  expect(secretsOf(w).map(s => s.name)).toEqual([AWS])
  expect(grantsOf(w)).toEqual([])
  expect(typeof r.result).toBe('string')
  expect(textOf(r)).toBe(`removed ${GH}. ${HINT}`)
  expect(w.session.appended()).toEqual([])
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'remove', names: [GH], outcome: 'approved', why: 'agent' })
})

test('remove_secret denied runs nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = `Keep ${GH}`
  expect(textOf(await callTool($, 'remove_secret', { name: GH }))).toBe(DENIED)
  w.askAnswer = 'reject'
  expect(textOf(await callTool($, 'remove_secret', { name: GH }))).toBe(DENIED)
  expect(callsOf(w, 'remove')).toEqual([])
  expect(secretsOf(w).length).toBe(2)
  expect(w.helper.values.get(GH)).toBe(FAKE)
  expect(logOf(w).filter(l => l.kind === 'remove').map(l => l.outcome)).toEqual(['denied', 'dismissed'])
})

test('request_grant for a secret already usable here asks nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  expect(textOf(await callTool($, 'request_grant', { name: GH }))).toBe(`${GH} is already usable here.`)
  expect(w.asks).toEqual([])
})

test('request_grant: the safe option first; this folder and the whole repo store the grant; the answer is the delta', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await callTool($, 'request_grant', { name: AWS })
  expect(w.asks[0]!.options).toEqual(["Don't allow", 'Allow in this folder', 'Allow in all worktrees of this repo'])
  expect(w.asks[0]!.question).toBe(`Claude asks to use ${AWS} ("AWS key", added in /elsewhere) in ${ROOT}. Go ahead?`)
  expect(grantsOf(w)).toMatchObject([{ name: AWS, key: ROOT, kind: 'path' }])
  expect(typeof r.result).toBe('string')
  expect(textOf(r)).toBe(`${AWS} is now usable here. ${HINT}`)
  expect(w.session.appended()).toEqual([])
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'grant', names: [AWS], outcome: 'path', why: 'agent' })
})

test('request_grant: "Allow in all worktrees of this repo" stores a repo grant on the main root', async ($, on) => {
  const w = world(on)
  w.askAnswer = 'Allow in all worktrees of this repo'
  await $.session.start(START)
  await callTool($, 'request_grant', { name: AWS })
  expect(grantsOf(w)).toMatchObject([{ name: AWS, key: MAIN, kind: 'repo' }])
})

test('request_grant denied or dismissed stores no grant', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = "Don't allow"
  expect(textOf(await callTool($, 'request_grant', { name: AWS }))).toBe(DENIED)
  w.askAnswer = 'reject'
  expect(textOf(await callTool($, 'request_grant', { name: AWS }))).toBe(DENIED)
  expect(grantsOf(w)).toEqual([])
  expect(logOf(w).filter(l => l.kind === 'grant').map(l => l.outcome)).toEqual(['denied', 'dismissed'])
})

test('the Bash grant dialog lists the safe option first, and an approval tells the model once', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, `aws s3 ls # $${AWS}`)
  expect(w.asks[0]!.options[0]).toBe("Don't allow")
  expect(w.asks[0]!.question).toBe(`Claude asks to use ${AWS} ("AWS key", added in /elsewhere) in ${ROOT}. Go ahead?`)
  const rows = notes(w)
  expect(rows.length).toBe(1)
  expect(rows[0]).toContain(`${AWS} is now usable here. ${HINT}`)
  await bashCall($, `aws s3 ls # $${AWS}`)
  expect(w.session.appended().length).toBe(1)
})

test('a denied Bash grant tells the model nothing extra', async ($, on) => {
  const w = world(on)
  w.askAnswer = "Don't allow"
  await $.session.start(START)
  await bashCall($, `aws s3 ls # $${AWS}`)
  expect(w.session.appended()).toEqual([])
})
