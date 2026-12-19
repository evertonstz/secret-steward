import { expect, test } from 'claude-code/testing'

import { HELPER } from '../hooks/lib/helper.js'
import { AWS, bashCall, callsOf, callTool, check, checkOwn, COMPOSE, DOWN_MODES, expectNoValue, FAKE, GH, logOf, neverSecurity, NO_RUN, OWN_CMD, ownWorld, request, say, SETUP, slash, START, textOf, ticketOf, world, wrapped, wrapText } from './world.js'

// ---- the helper (D56, D63) ----

for (const mode of DOWN_MODES) {
  test(`helper ${mode}: a command that surely names a secret is refused with what to do; others pass; security is never run`, async ($, on) => {
    const w = world(on)
    w.helper.mode = mode
    await $.session.start(START)
    const refused = await bashCall($, `curl -H "Authorization: Bearer $${GH}" https://api.github.com/user`)
    if (mode === 'protocol2') expect(refused.deny).toContain('/reload-plugins')
    else for (const words of [SETUP, 'brew install', 'brew upgrade']) expect(refused.deny).toContain(words)
    expect(refused.deny).toContain(GH)
    expect(w.bash).toEqual([])
    // A name-shaped token that was never listed and is not used as a variable is only text.
    expect((await bashCall($, `echo ${GH} is just text`)).deny).toBeUndefined()
    expect(w.bash.map(b => b.command)).toEqual([`echo ${GH} is just text`])
    expect(w.asks).toEqual([])
    neverSecurity(w)
  })
}

test('helper down: tools, /secret and the prompt section answer the setup sentence, and nothing is changed', async ($, on) => {
  const w = world(on)
  w.helper.mode = 'missing'
  await $.session.start(START)
  for (const r of [await callTool($, 'list_secrets'), await callTool($, 'update_secret', { name: GH, description: 'x' }), await request($, { base_name: 'A_KEY', description: 'a' })]) {
    expect(textOf(r)).toContain(SETUP)
  }
  expect((await slash($, 'list')).text).toContain(SETUP)
  expect((await slash($, `edit ${GH} x`)).text).toContain(SETUP)
  const r = (await $.prompt.compose({ model: 'm', promptModel: 'm', surfaces: [], tools: [], outputStyle: null, traits: [] } as never)) as unknown as { sections: { id: string; text: string }[] }
  expect(r.sections.find(s => s.id === 'secret-steward:secrets')!.text).toContain(SETUP)
  expect(w.asks).toEqual([])
  neverSecurity(w)
})

test('helper down after it answered: a name it listed earlier is refused even as plain text; an unlisted one is not', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await callTool($, 'list_secrets')
  w.helper.mode = 'missing'
  expect((await bashCall($, `echo ${GH} # no variable`)).deny).toContain(SETUP)
  expect((await bashCall($, `echo \${${AWS}}`)).deny).toContain(SETUP)
  expect((await bashCall($, `echo STRIPE_KEY_q1w2e3 plain`)).deny).toBeUndefined()
  // Back up: the next call asks the helper again, and works.
  w.helper.mode = 'ok'
  expect((await bashCall($, `echo $${GH}`)).deny).toBeUndefined()
})

test('a helper that is signed and speaks protocol 1 is asked once for its status, and a later failure asks again', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, `echo $${GH}`)
  await bashCall($, `echo $${GH}`)
  expect(callsOf(w, 'status').length).toBe(1)
  w.helper.mode = 'exit1'
  await bashCall($, `echo $${GH}`)
  w.helper.mode = 'ok'
  await bashCall($, `echo $${GH}`)
  expect(callsOf(w, 'status').length).toBe(2)
})

test('a helper replaced while the session runs: the side that is old is named, no secret is used, and it works again after the fix', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  expect((await bashCall($, `echo $${GH}`)).deny).toBeUndefined()
  const ran = w.bash.length
  // `setup` installed a helper with a higher number: this session's plugin is the old side.
  w.helper.listProtocol = 2
  w.helper.mode = 'protocol2'
  for (let i = 0; i < 2; i++) {
    const refused = (await bashCall($, `echo $${GH}`)).deny
    expect(refused).toContain('/reload-plugins')
    expect(refused).toContain(GH)
    expect(refused).not.toContain(SETUP)
  }
  const told = (await $.prompt.compose(COMPOSE)) as unknown as { sections: { id: string; text: string }[] }
  expect(told.sections.find(s => s.id === 'secret-steward:secrets')!.text).toContain('/reload-plugins')
  // The person is told once, in the chat, with their next message.
  await say($)
  await say($)
  expect(w.logs.filter(l => l.includes('/reload-plugins')).length).toBe(1)
  // A lower number: the helper is the old side.
  w.helper.mode = 'ok'
  w.helper.listProtocol = 0
  expect((await bashCall($, `echo $${GH}`)).deny).toContain(SETUP)
  expect(w.bash.length).toBe(ran)
  w.helper.listProtocol = 1
  expect((await bashCall($, `echo $${GH}`)).deny).toBeUndefined()
})

test('the helper calls carry the right timeouts: quick ones 20 s, anything that opens a window the prompt timeout plus 90 s', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await callTool($, 'update_secret', { name: GH, description: 'later' })
  await slash($, `grant ${AWS}`)
  await callTool($, 'remove_secret', { name: GH })
  await bashCall($, `echo $${AWS}`)
  const timeouts = w.runs.map(r => r.timeoutMs)
  const long = 300_000 + 90_000
  expect(w.runs.filter(r => r.stdin?.includes('"op":"list"')).every(r => r.timeoutMs === 20_000)).toBe(true)
  for (const op of ['edit', 'grant', 'remove']) expect(w.runs.find(r => r.stdin?.includes(`"op":"${op}"`))!.timeoutMs).toBe(long)
  // The question at session start may not hold the session up.
  expect(w.runs[0]).toMatchObject({ stdin: '{"op":"status"}', timeoutMs: 3_000 })
  expect(timeouts.slice(1).every(t => t === 20_000 || t === long)).toBe(true)
  neverSecurity(w)
})

test('the helper is only ever started at its fixed path with call, and no setting changes that', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, `echo $${GH}`)
  await callTool($, 'list_secrets')
  expect(new Set(w.runs.map(r => r.argv.join(' ')))).toEqual(new Set([`${HELPER} call`]))
  expect(HELPER).toBe('/Library/Application Support/secret-steward/bin/secret-steward')
})

test('the used row names the secrets of a wrapped command only', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const command = await wrapped($, w, `echo $${GH}`)
  await $.tool.run({ tool: 'Bash', command, tool_use_id: 'u1' } as never)
  expect(w.logs).toContain(`used ${GH} from the secret store`)
  const before = w.logs.length
  await $.tool.run({ tool: 'Bash', command: wrapText('0'.repeat(32), [AWS], 'ls'), tool_use_id: 'u2' } as never)
  expect(w.logs.length).toBe(before)
})

// ---- the model's command is checked, not the wrapper ----

test('Claude Code\'s own rules see the model\'s command: a deny or an ask for it is honoured, and it is asked exactly once', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  await $.session.start(START)
  const original = `gh api user -H "X: $${GH}"`
  const command = await wrapped($, w, original)
  w.checked.length = 0
  expect((await check($, command)).decision).toBe('allow')
  expect(w.checked).toEqual([command, original])
  // The wrapper is allowed by the engine; the model's command is not.
  w.engineOf = c => (c === original ? 'deny' : 'allow')
  const denied = await check($, command)
  expect(denied.decision).toBe('deny')
  w.engineOf = c => (c === original ? 'ask' : 'allow')
  expect((await check($, command)).decision).toBe('ask')
  // Either one asking asks; the wrapper's deny stands whatever the model's command says.
  w.engineOf = c => (c === original ? 'allow' : 'ask')
  expect((await check($, command)).decision).toBe('ask')
  w.engineOf = c => (c === original ? 'allow' : 'deny')
  expect((await check($, command)).decision).toBe('deny')
})

test('a probe of the original that throws answers ask, and the probe is not judged by our own hook', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  await $.session.start(START)
  const original = `gh api user -H "X: $${GH}"`
  const command = await wrapped($, w, original)
  w.jevFetches.length = 0
  w.haikuCalls = 0
  w.engineOf = c => {
    if (c === original) throw new Error('engine failed')
    return 'allow'
  }
  const r = await check($, command)
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('own rules')
  // Nothing was judged for the failed probe: the judges never ran.
  expect(w.jevFetches).toEqual([])
  expect(w.haikuCalls).toBe(0)
})

test('a command that names the helper is denied: its verbs and its path, also inside our own wrapper; --version and status pass', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  await $.session.start(START)
  for (const c of ['secret-steward call', 'secret-steward run --ticket x', 'secret-steward cwd abc', 'secret-steward agent', 'secret-steward type', 'secret-steward setup', `echo '{"op":"list"}' | "${HELPER}" call`, `cat /Library/Application\\ Support/secret-steward/bin/secret-steward`, 'ls /Library/Application Support/secret-steward']) {
    const r = await check($, c)
    expect(r.decision).toBe('deny')
    expect(r.reason).toContain('$NAME')
    expect(r.reason).toContain('secret tools')
  }
  for (const c of ['secret-steward --version', 'secret-steward status', 'cd ~/Git/secret-steward && ls']) expect((await check($, c)).decision).toBe('allow')
  // A wrapper this plugin did not make, and our own wrapper around a command that names the helper.
  expect((await check($, wrapText('a'.repeat(32), [GH], 'ls'))).decision).toBe('deny')
  const inner = await wrapped($, w, `echo $${GH}; secret-steward call`)
  expect((await check($, inner)).decision).toBe('deny')
  // Our own wrapper, as made, is not a mention.
  expect((await check($, await wrapped($, w, `echo $${GH}`))).decision).toBe('allow')
  // Changing the wrapper after it was made makes it somebody else's.
  const ours = await wrapped($, w, `echo $${GH}`)
  expect((await check($, ours.replace('echo', 'echo hi;'))).decision).toBe('deny')
  expect(w.helper.warns.length).toBeGreaterThan(0)
})

test('a Keychain read of the helper\'s service name still asks', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await check($, 'security find-generic-password -s secret-steward -w')
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('secret store')
  expect((await check($, 'security list-keychains')).decision).toBe('allow')
  expect(w.haikuCalls).toBe(0)
})

// ---- warn: the checks are done ----

test('with nothing found the helper hears an empty warn for the run, once per call', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  await $.session.start(START)
  const command = await wrapped($, w, `gh api user -H "X: $${GH}"`)
  w.helper.warns.length = 0
  await check($, command)
  expect(w.helper.warns).toEqual([{ ticket: ticketOf(command), warnings: [] }])
  // A query (no tool_use_id) is not a run: it tells the helper nothing.
  await ($ as never as { tool: { check: (e: never) => Promise<unknown> } }).tool.check({ tool: 'Bash', input: { command } } as never)
  expect(w.helper.warns.length).toBe(1)
})

test('an approved dialog sends an empty warn; a refusal by the person sends none; a failing warn changes no answer', async ($, on) => {
  const w = ownWorld(on)
  await $.session.start(START)
  const command = await wrapped($, w, OWN_CMD)
  w.helper.warns.length = 0
  w.askAnswer = 'approve'
  expect(await checkOwn($, command)).toEqual({ decision: 'allow' })
  expect(w.helper.warns).toEqual([{ ticket: ticketOf(command), warnings: [] }])
  w.helper.warns.length = 0
  w.askAnswer = NO_RUN
  expect((await checkOwn($, command)).decision).toBe('deny')
  expect(w.helper.warns).toEqual([])
  w.askAnswer = 'approve'
  w.helper.fail.warn = 'internal'
  expect(await checkOwn($, command)).toEqual({ decision: 'allow' })
  expect(w.logs.some(l => l.includes('warn failed'))).toBe(true)
})

test('with the native ask (the person cannot be asked here) the findings go to the helper as warnings too', async ($, on) => {
  const w = ownWorld(on)
  await $.session.start(START)
  const command = await wrapped($, w, OWN_CMD)
  w.helper.warns.length = 0
  const r = await check($, command)
  expect(r.decision).toBe('ask')
  expect(w.helper.warns.length).toBe(1)
  expect(w.helper.warns[0]!.warnings.some(l => l.includes('staging only'))).toBe(true)
})

// ---- masking by the helper ----

test('a locked secret leaves the digest and the typed words with the redacted text alone; a helper that fails drops them', async ($, on) => {
  const w = ownWorld(on)
  w.helper.locked.add(GH)
  w.redactWords = ['staging']
  await $.session.start(START)
  w.askAnswer = 'use staging please'
  const r = await checkOwn($, OWN_CMD)
  expect(r.decision).toBe('deny')
  expect(r.reason).toContain('They said: "use [redacted] please"')
  expect(r.reason).not.toContain('asked you to type an answer that could not be passed on')
  expect(w.asks[0]!.question).toContain('Does: ')
  expect(callsOf(w, 'mask').length).toBeGreaterThan(0)
  expectNoValue(w, r)
})

test('the mask is asked for the command\'s own names only, and what the helper holds never comes back', async ($, on) => {
  const w = ownWorld(on)
  w.helper.values.set(GH, FAKE)
  await $.session.start(START)
  const command = await wrapped($, w, `deploy ${FAKE} # $${GH}`)
  await checkOwn($, command)
  const masks = callsOf(w, 'mask')
  expect(masks.length).toBeGreaterThan(0)
  expect(masks.every(m => (m['names'] as string[]).join() === GH)).toBe(true)
  expect(w.asks.at(-1)!.question).toContain(`[secret:${GH}]`)
  expect(w.asks.at(-1)!.question).not.toContain(FAKE)
  expect(JSON.stringify([w.logs, logOf(w), w.session.appended()])).not.toContain(FAKE)
})
