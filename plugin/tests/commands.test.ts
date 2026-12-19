import { expect, test } from 'claude-code/testing'

import { HELPER, unwrapCommand } from '../hooks/lib/helper.js'
import { AWS, bashCall, callsOf, check, expectNoValue, GH, grantsOf, haikuJson, logOf, MAIN, ROOT, secret, START, ticketOf, world, wrapped, wrapText } from './world.js'

// ---- the prompt section ----

test('prompt.compose appends a session section listing only the secrets usable here', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = (await $.prompt.compose({ model: 'm', promptModel: 'm', surfaces: [], tools: [], outputStyle: null, traits: [] } as never)) as {
    sections: { id: string; scope: string; text: string }[]
  }
  const section = r.sections.find(s => s.id.startsWith('secret-steward'))!
  expect(section.scope).toBe('session')
  expect(section.text).toContain(`- ${GH}: GitHub token for gh`)
  expect(section.text).not.toContain(AWS)
  expect(section.text).not.toContain('AWS key')
  expect(w.specs.map(s => s.name)).toEqual(['request_secret', 'list_secrets', 'update_secret', 'remove_secret', 'request_grant', 'add_rule'])
  expect(w.specs.every(s => s.isDeferred === false)).toBe(true)
  expect(w.specs[0]!.inputSchema['required']).toEqual(['base_name', 'description'])
  expect(w.specs.every(s => s.inputSchema['additionalProperties'] === false)).toBe(true)
  expect(w.commands).toEqual(['secret'])
})

// ---- a command is wrapped ----

test('tool.call on a usable name wraps the command exactly as the protocol shows, and leaves run_in_background as the model set it', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const command = `curl -H "Authorization: Bearer $${GH}" https://api.github.com/user`
  expect((await bashCall($, command)).deny).toBeUndefined()
  expect(w.bash.length).toBe(1)
  const ticket = ticketOf(w.bash[0]!.command)
  expect(w.bash[0]!.command).toBe(wrapText(ticket, [GH], command))
  expect(w.bash[0]!.run_in_background).toBeUndefined()
  expect(w.asks).toEqual([])
  // Another call gets another ticket, and a background run stays one.
  await bashCall($, command, { run_in_background: true })
  expect(ticketOf(w.bash[1]!.command)).not.toBe(ticket)
  expect(w.bash[1]!.run_in_background).toBe(true)
  await bashCall($, command, { run_in_background: false })
  expect(w.bash[2]!.run_in_background).toBe(false)
  // The helper is the program the protocol names, run with `call`, and no other program ran.
  expect(w.runs.every(r => r.argv[0] === HELPER && r.argv[1] === 'call')).toBe(true)
})

test('tool.call wraps a command with single quotes and newlines whole, and the wrapper reads back to it', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const command = `echo 'it'"'"'s' && psql -c "select 1"\nline two $${GH} '\n'\nlast line # it's $${AWS}`
  const tricky = command.replace(/\\n/g, '\n')
  await bashCall($, tricky)
  const out = w.bash[0]!.command
  expect(out).toBe(wrapText(ticketOf(out), [GH, AWS], tricky))
  expect(out).toContain("'\\''")
  expect(unwrapCommand(out)?.command).toBe(tricky)
  // The ask for AWS (not usable here) was approved by the default answer.
  expect(w.asks.length).toBe(1)
})

test('tool.call names the root and the main root, and a path with a space is quoted as one argument', async ($, on) => {
  const w = world(on)
  w.root = '/work/my repo'
  w.vcs = { root: '/work/my repo', mainRoot: null }
  await $.session.start({ ...START, cwd: '/work/my repo' })
  w.helper.secrets = [secret(GH, 'GitHub token for gh', '/work/my repo')]
  await bashCall($, `echo $${GH}`)
  const out = w.bash[0]!.command
  expect(out).toBe(wrapText(ticketOf(out), [GH], `echo $${GH}`, { root: "'/work/my repo'", main: null }))
})

test('after /cd the workspace is the new folder: its secrets run there, those of the old one ask', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, `echo $${GH}`)
  expect(w.asks.length).toBe(0)
  w.root = '/work/other'
  w.vcs = { root: '/work/other', mainRoot: null }
  w.askAnswer = "Don't allow"
  expect((await bashCall($, `echo $${GH}`)).deny).toContain(GH)
  expect(w.asks.length).toBe(1)
  w.helper.secrets = [secret(GH, 'GitHub token for gh', '/work/other')]
  await bashCall($, `echo $${GH}`)
  const out = w.bash.at(-1)!.command
  expect(out).toBe(wrapText(ticketOf(out), [GH], `echo $${GH}`, { root: '/work/other', main: null }))
})

test('a shell cd does not move the workspace', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.cwd = '/work/other'
  await bashCall($, `echo $${GH}`)
  expect(w.bash[0]!.command).toContain(` --root ${ROOT} `)
})

test('tool.call passes a command with an unknown name or no name unchanged', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, 'echo $UNKNOWN_KEY_abc123')
  await bashCall($, 'ls -la')
  expect(w.bash.map(b => b.command)).toEqual(['echo $UNKNOWN_KEY_abc123', 'ls -la'])
  expect(w.bash.every(b => b.run_in_background === undefined)).toBe(true)
})

// ---- a secret that is not usable here ----

test('a name that is not usable here asks; "Allow in this folder" stores a path grant and proceeds', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await bashCall($, `aws s3 ls # $${AWS}`)
  expect(w.asks.length).toBe(1)
  expect(w.asks[0]!.question).toContain(AWS)
  expect(w.asks[0]!.options).toEqual(["Don't allow", 'Allow in this folder', 'Allow in all worktrees of this repo'])
  expect(grantsOf(w)).toMatchObject([{ name: AWS, key: ROOT, kind: 'path' }])
  expect(w.bash[0]!.command).toBe(wrapText(ticketOf(w.bash[0]!.command), [AWS], `aws s3 ls # $${AWS}`))
  expect(callsOf(w, 'grant')).toMatchObject([{ name: AWS, by: 'person', key: ROOT, kind: 'path' }])
  // The grant stands: no second question.
  await bashCall($, `aws s3 ls # $${AWS}`)
  expect(w.asks.length).toBe(1)
})

test('"Allow in all worktrees of this repo" stores a repo grant on the main root', async ($, on) => {
  const w = world(on)
  w.askAnswer = 'Allow in all worktrees of this repo'
  await $.session.start(START)
  await bashCall($, `echo $${AWS}`)
  expect(grantsOf(w)).toMatchObject([{ name: AWS, key: MAIN, kind: 'repo' }])
})

test('without a main root the dialog has no worktree option', async ($, on) => {
  const w = world(on)
  w.vcs = { root: ROOT, mainRoot: null }
  await $.session.start(START)
  await bashCall($, `echo $${AWS}`)
  expect(w.asks[0]!.options).toEqual(["Don't allow", 'Allow in this folder'])
})

test('"Don\'t allow" and a dismissed dialog both deny the call and store nothing', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.askAnswer = "Don't allow"
  const denied = await bashCall($, `echo $${AWS}`)
  expect(denied.deny).toContain(AWS)
  w.askAnswer = 'reject'
  expect((await bashCall($, `echo $${AWS}`)).deny).toContain(AWS)
  expect(grantsOf(w)).toEqual([])
  expect(w.bash).toEqual([])
})

// ---- the leak judges ----

test('tool.check: Jev at 0.05 lets the engine decide, with no Haiku call', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  await $.session.start(START)
  expect((await check($, `curl -H "Authorization: Bearer $${GH}" https://api.github.com/user`)).decision).toBe('allow')
  expect(w.haikuCalls).toBe(0)
  expect(w.jevFetches.length).toBe(1)
})

test('tool.check: Jev at 0.995 asks, with no Haiku call', async ($, on) => {
  const w = world(on)
  w.jevP = 0.995
  await $.session.start(START)
  const r = await check($, `echo $${GH}`)
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain(GH)
  expect(w.haikuCalls).toBe(0)
  expect(logOf(w).at(-1)).toMatchObject({ kind: 'check', outcome: 'ask', names: [GH], jev: 0.995 })
})

test('tool.check: Jev at 0.5 goes to Haiku: leak asks, use passes, unsure asks', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.haikuText = haikuJson('leak')
  expect((await check($, `echo "$${GH}" > a.txt`)).decision).toBe('ask')
  w.haikuText = haikuJson('use')
  expect((await check($, `gh api user -H "X: $${GH}"`)).decision).toBe('allow')
  w.haikuText = haikuJson('unsure')
  expect((await check($, `tool --token "$${GH}"`)).decision).toBe('ask')
  expect(w.haikuCalls).toBe(3)
})

test('tool.check: a repeated command is not judged twice', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await check($, `gh api user -H "X: $${GH}"`)
  await check($, `gh api user -H "X: $${GH}"`)
  expect(w.haikuCalls).toBe(1)
})

test('tool.check: with no TypeSafe key only Haiku judges', async ($, on) => {
  const w = world(on, { noKey: true })
  await $.session.start(START)
  expect((await check($, `gh api user -H "X: $${GH}"`)).decision).toBe('allow')
  expect(w.jevFetches).toEqual([])
  expect(w.haikuCalls).toBe(1)
})

test('tool.check: Jev failing twice falls back to Haiku', async ($, on) => {
  const w = world(on)
  w.jevP = 'error'
  await $.session.start(START)
  expect((await check($, `gh api user -H "X: $${GH}"`)).decision).toBe('allow')
  expect(w.jevFetches.length).toBe(2)
  expect(w.haikuCalls).toBe(1)
})

test('tool.check: Haiku failing twice asks, fail closed', async ($, on) => {
  const w = world(on)
  w.haikuText = 'error'
  await $.session.start(START)
  const r = await check($, `gh api user -H "X: $${GH}"`)
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('could not')
  expect(w.haikuCalls).toBe(2)
})

test('tool.check unwraps our own wrapper and judges the model\'s command, not the helper call', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const original = `gh api user -H "X: $${GH}"`
  const command = await wrapped($, w, original)
  expect((await check($, command)).decision).toBe('allow')
  expect(w.haikuPrompts.length).toBe(1)
  expect(w.haikuPrompts[0]).toContain('gh api user')
  for (const sent of [w.haikuPrompts[0]!, w.jevFetches[0]!]) {
    expect(sent).not.toContain('secret-steward')
    expect(sent).not.toContain(ticketOf(command))
  }
})

test('tool.check never gives the judges a secret\'s description', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await check($, `curl -sH "Authorization: Bearer $${GH}" https://api.github.com/user`)
  expect(w.haikuPrompts[0]).not.toContain('GitHub token for gh')
  expect(w.jevFetches.length).toBe(1)
})

test('tool.check keeps the engine\'s deny and never asks over it', async ($, on) => {
  const w = world(on)
  w.engineVerdict = 'deny'
  w.haikuText = haikuJson('leak')
  await $.session.start(START)
  expect((await check($, `echo $${GH}`)).decision).toBe('deny')
  expect((await check($, 'security find-generic-password -s claude-secret-steward -w')).decision).toBe('deny')
})

test('tool.check asks for a Keychain read whose service name is built at run time', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await check($, 'security find-generic-password -s "claude-secret-$(echo input)" -w')
  expect(r.decision).toBe('ask')
  expect(w.haikuCalls).toBe(0)
  expect((await check($, 'security list-keychains')).decision).toBe('allow')
})

test('tool.check asks when a command reads the Keychain item without our prefix', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const r = await check($, `security find-generic-password -s claude-secret-steward -a ${GH} -w`)
  expect(r.decision).toBe('ask')
  expect(r.reason).toContain('secret store')
  expect(w.haikuCalls).toBe(0)
  expect((await check($, 'security dump-keychain')).decision).toBe('ask')
})

test('tool.judge: auto mode asks the person for a command we wrapped, and leaves others to the classifier', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const judge = (command: string) =>
    $.tool.judge({ tool: 'Bash', input: { command }, tool_use_id: 'u1' } as never) as Promise<{ decision: string; reason?: string }>
  const rewritten = await judge(await wrapped($, w, `gh api user -H "X: $${GH}"`))
  expect(rewritten.decision).toBe('ask')
  expect(rewritten.reason).toContain(GH)
  expect((await judge(`gh api user -H "X: $${GH}"`)).decision).toBe('allow')
})

// ---- the result of a command ----

test('tool.run leaves the engine result as it came, with its ref: the plugin scrubs nothing and holds no value', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.bashOut = { stdout: `got [secret:${GH}]`, stderr: '' }
  const command = await wrapped($, w, `echo $${GH}`)
  const r = (await $.tool.run({ tool: 'Bash', command, tool_use_id: 'u1' } as never)) as { result: { stdout: string }; ref?: number }
  expect(r.ref).toBe(1)
  expect(r.result.stdout).toBe(`got [secret:${GH}]`)
  expectNoValue(w, r)
})

test('tool.run leaves a failed command as it came', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  w.bashError = 'Exit code 1\nnot found'
  const command = await wrapped($, w, `curl -H "X: $${GH}" x`)
  const r = (await $.tool.run({ tool: 'Bash', command, tool_use_id: 'u1' } as never)) as { isError?: boolean; deny?: string }
  expect(r.isError).toBe(true)
  expect(r.deny).toBeUndefined()
})
