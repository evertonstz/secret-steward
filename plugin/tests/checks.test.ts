import { expect, test } from 'claude-code/testing'

import { HELPER } from '../hooks/lib/helper.js'
import { alwaysWorld, AWS, callTool, check, fakeHelper, GH, logOf, NO_MAIN, OWN_CMD, ROOT, ruled, secret, slash, START, textOf, ticketOf, world, wrapped } from './world.js'

// ---- what the helper is told when the checks did not run ----

test('a check that could not list the secrets does not tell the helper that the checks are done', async ($, on) => {
  const w = alwaysWorld(on)
  await $.session.start(START)
  const command = await wrapped($, w, OWN_CMD)
  w.helper.warns.length = 0
  // Only `list` fails, for a moment: the helper would still hear a warn.
  w.helper.onCall = op => {
    w.helper.fail = op === 'list' ? { list: 'internal' } : {}
  }
  const r = await check($, command)
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('could not check')
  expect(w.helper.warns).toEqual([])
})

test('a Keychain read that no judge looked at does not tell the helper that the checks are done', async ($, on) => {
  const w = world(on, { secrets: [{ ...secret(GH, 'GitHub token for gh'), level: 'always' }] })
  await $.session.start(START)
  const command = await wrapped($, w, `security dump-keychain # $${GH}`)
  w.helper.warns.length = 0
  expect((await check($, command)).decision).toBe('ask')
  expect(w.haikuCalls).toBe(0)
  expect(w.helper.warns).toEqual([])
})

test('a command let through by /secret allow tells the helper that the person allowed it and nothing checked it', async ($, on) => {
  const w = alwaysWorld(on)
  w.jevRule = { rule_1: 0.95 }
  w.rulesAnswer = { rule_1: 'broken' }
  await $.session.start(START)
  expect((await check($, await wrapped($, w, OWN_CMD))).decision).toBe('deny')
  await slash($, 'allow')
  w.helper.warns.length = 0
  // The engine checks the call itself, so the one allowance is used here.
  const command = await wrapped($, w, OWN_CMD)
  expect(w.bash.map(b => b.command)).toEqual([command])
  expect(w.helper.warns).toEqual([{ ticket: ticketOf(command), warnings: ['Allowed by the person, not checked.'] }])
})

test('a Keychain read asks also when the helper is silent', async ($, on) => {
  const w = world(on)
  w.helper.mode = 'missing'
  await $.session.start(START)
  const r = await check($, 'security find-generic-password -s made-up -w')
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('reads the secret store directly')
  expect((await check($, 'security list-keychains')).decision).toBe('allow')
})

// ---- Monitor runs shell commands too ----

const monitor = ($: unknown, command: string) =>
  ($ as { tool: { call: (e: never) => Promise<unknown> } }).tool.call({ tool: 'Monitor', command, description: 'd', timeout_ms: 1000, tool_use_id: 'm1' } as never) as Promise<{ deny?: string }>
const checkMonitor = ($: unknown, command: string, id: string) =>
  ($ as { tool: { check: (e: never) => Promise<unknown> } }).tool.check({ tool: 'Monitor', input: { command, description: 'd', timeout_ms: 1000 }, tool_use_id: id } as never) as Promise<{ decision: string; reason?: string }>

test('Monitor: a command that names a secret is refused and told to use Bash, also when the helper is silent; others run', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await monitor($, `curl -H "X: $${GH}" https://api.github.com`)
  expect(r.deny).toContain(GH)
  expect(r.deny).toContain('Bash')
  expect((await monitor($, 'tail -f app.log')).deny).toBeUndefined()
  expect((await monitor($, 'echo NOT_LISTED_abc123')).deny).toBeUndefined()
  w.helper.mode = 'missing'
  expect((await monitor($, `echo $${GH}`)).deny).toContain(GH)
  expect(w.monitors).toEqual(['tail -f app.log', 'echo NOT_LISTED_abc123'])
})

test('Monitor: the helper is guarded and a Keychain read asks, as in Bash', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const own = await wrapped($, w, `echo $${GH}`)
  for (const [i, command] of [`'${HELPER}' list`, own].entries()) {
    const r = await checkMonitor($, command, `g${i}`)
    expect(r.decision).toBe('deny')
    expect(r.reason).toContain('only the plugin runs the secret helper')
  }
  const read = await checkMonitor($, 'security dump-keychain', 'k')
  expect(read.decision).toBe('ask')
  expect(read.reason).toContain('reads the secret store directly')
  expect((await checkMonitor($, 'tail -f secret-steward.log', 'ok')).decision).toBe('allow')
})

// ---- where the Jev key may come from ----

const keyed = (value: string) => ({ env: { TYPESAFE_API_KEY: value } })

test('the Jev key comes from the user or managed settings, never from a project', async ($, on) => {
  const w = world(on, { noKey: true })
  await $.session.start(START)
  w.settings = { merged: keyed('project-key'), project: keyed('project-key'), local: keyed('local-key') }
  await check($, `echo one # $${GH}`)
  expect(w.jevKeys).toEqual([])
  w.settings = { ...w.settings, user: keyed('user-key') }
  await check($, `echo two # $${GH}`)
  w.settings = { ...w.settings, policy: keyed('managed-key') }
  await check($, `echo three # $${GH}`)
  expect(w.jevKeys).toEqual(['user-key', 'managed-key'])
})

test('a Jev key in the environment that a project put there is not used', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await check($, `echo one # $${GH}`)
  expect(w.jevKeys).toEqual(['test-key'])
  // The engine puts the `env` of every settings file in the environment.
  w.settings = { project: keyed('test-key') }
  await check($, `echo two # $${GH}`)
  expect(w.jevKeys).toEqual(['test-key'])
})

// ---- the log of a declined touch ----

test('a touch the person declined is logged as denied, whatever the change was', async ($, on) => {
  const w = world(on, { secrets: [ruled(GH, [['ask', 'staging only']]), secret(AWS, 'AWS key', '/elsewhere')], grants: [{ name: GH, key: ROOT, kind: 'path', at: 1 }] })
  await $.session.start(START)
  w.helper.fail = { add: 'declined', set_value: 'declined', edit: 'declined', rule_kind: 'declined', rule_remove: 'declined', grant: 'declined', revoke: 'declined', remove: 'declined' }
  const changes = ['add NEW_KEY a key', `set ${GH}`, `level ${GH} always`, `rule kind ${GH} 1 block`, `rule rm ${GH} 1`, `grant ${AWS}`, `revoke ${GH}`, `rm ${GH}`]
  const logged: string[][] = []
  for (const args of changes) {
    const before = logOf(w).length
    await slash($, args)
    logged.push([args, ...logOf(w).slice(before).map(l => l.outcome)])
  }
  expect(logged).toEqual(changes.map(args => [args, 'denied']))
})

// ---- the fake helper answers as the real one ----

test('the fake helper refuses what only the person may loosen, and an unknown rule', async (_, on) => {
  const w = world(on, { secrets: [{ ...ruled(GH, [['block', NO_MAIN]]), level: 'session', programs: ['psql'] }] })
  const ask = async (request: object) => (JSON.parse((await fakeHelper(w, JSON.stringify({ name: GH, ...request }))).stdout) as { error?: string }).error
  for (const loose of [{ op: 'edit', level: 'open' }, { op: 'edit', programs: [] }, { op: 'edit', programs: ['psql', 'curl'] }, { op: 'rule_kind', id: 1, kind: 'ask' }, { op: 'rule_remove', id: 1 }]) {
    expect(await ask({ ...loose, by: 'agent' })).toBe('not_allowed')
  }
  for (const op of ['rule_kind', 'rule_remove']) expect(await ask({ op, id: 9, kind: 'ask', by: 'person' })).toBe('invalid')
  expect(await ask({ op: 'edit', level: 'always', by: 'agent' })).toBeUndefined()
  expect(await ask({ op: 'rule_remove', id: 1, by: 'person' })).toBeUndefined()
})

test('a project key that is still in the environment after the session moved to another project is not used', async ($, on) => {
  const w = world(on)
  w.settings = { project: keyed('test-key') }
  await $.session.start(START)
  w.settings = { project: {} }
  await check($, `echo one # $${GH}`)
  expect(w.jevKeys).toEqual([])
})

test('a new value that was stored is never answered or logged as nothing changed, also when the rest was declined', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.helper.fail = { edit: 'declined' }
  const r = await callTool($, 'update_secret', { name: GH, new_value: true, level: 'always' })
  expect(textOf(r)).toContain('The new value was stored, but the rest was not changed.')
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'update', outcome: 'value stored, rest denied' })
})
