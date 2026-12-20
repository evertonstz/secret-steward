import { expect, test } from 'claude-code/testing'

import { callsOf, check, checkId, expectNoFileText, expectNoValue, FAKE, GH, logOf, MARK, notes, NO_MAIN, promptsOf, ROOT, ruled, ruleWorld, RUN, SQL, START, world } from './world.js'

test('a script the command runs goes to the rules judge, under its absolute path, after the command', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `SELECT '${MARK}';`)
  await $.session.start(START)
  expect((await check($, RUN)).decision).toBe('allow')
  expect(w.ruleCalls).toBe(1)
  expect(promptsOf(w)[0]).toContain(`</command>\n<files>\n--- ${SQL}\nSELECT '${MARK}';\n</files>`)
  expectNoFileText(w, MARK)
})

test('never to Jev, the leak judge, the digest, the log, the store, a dialog, a reason or a transcript row', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN], ['ask', 'staging only']])
  w.files.set(SQL, `SELECT '${MARK}';`)
  w.jevRule = { rule_2: 0.95 }
  w.rulesAnswer = { rule_2: 'broken' }
  await $.session.start(START)
  const asked = await check($, RUN)
  expect(asked.decision).toBe('ask')
  expect(w.digestPrompts.length).toBe(1)
  expect(w.rulePrompts[0]).toContain(MARK)
  w.jevRule = { rule_1: 0.95 }
  w.rulesAnswer = { rule_1: 'broken' }
  const refused = await check($, `psql -f q.sql -v x=1 # $${GH}`)
  expect(refused.decision).toBe('deny')
  expect(w.logs.length).toBeGreaterThan(0)
  expect(logOf(w).length).toBe(2)
  expectNoFileText(w, MARK, asked, refused)
  expectNoValue(w, asked, refused)
})

test('Jev gets its request unchanged: no files, the command as before', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `SELECT '${MARK}';`)
  await $.session.start(START)
  await check($, RUN)
  expect(w.jevBodies.length).toBe(1)
  expect(w.jevBodies[0]!.state).toMatchObject({ command: RUN })
  expect(JSON.stringify(w.jevBodies[0])).not.toContain('<files>')
})

test('nothing is read for a secret without rules, or a command with no file', async ($, on) => {
  const w = world(on)
  w.jevP = 0.05
  w.files.set(SQL, 'SELECT 1;')
  await $.session.start(START)
  await check($, RUN)
  expect(w.reads).toEqual([])
})

test('no file in the command, no read and the prompt is as before', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  await $.session.start(START)
  await check($, `git push origin feature # $${GH}`)
  expect(w.reads).toEqual([])
  expect(w.rulePrompts[0]).not.toContain('<files>')
  expect(w.rulePrompts[0]!.endsWith('</command>')).toBe(true)
})

test('each path form reaches the judge: -f, <, $(cat), \\i, an interpreter, source, a direct path, ~/ and a variable', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  await $.session.start(START)
  const cases: [string, string][] = [
    [`psql -f a.sql # $${GH}`, `${ROOT}/a.sql`],
    [`psql < b.sql # $${GH}`, `${ROOT}/b.sql`],
    [`psql -c "$(cat c.sql)" # $${GH}`, `${ROOT}/c.sql`],
    [`psql -c '\\i d.sql' # $${GH}`, `${ROOT}/d.sql`],
    [`node e.js # $${GH}`, `${ROOT}/e.js`],
    [`source f.sh; echo # $${GH}`, `${ROOT}/f.sh`],
    [`./g.sh # $${GH}`, `${ROOT}/g.sh`],
    [`psql -f ~/h.sql # $${GH}`, '/fake/user/h.sql'],
    [`D=/srv/x; psql -f $D/i.sql # $${GH}`, '/srv/x/i.sql'],
    [`cd /srv/y && bash j.sh # $${GH}`, '/srv/y/j.sh'],
  ]
  for (const [, path] of cases) w.files.set(path, `-- ${path}`)
  for (const [command, path] of cases) {
    w.rulePrompts.length = 0
    await check($, command)
    expect(w.rulePrompts[0]).toContain(`--- ${path}\n-- ${path}\n</files>`)
  }
})

test('the cwd comes from the session, not from the start folder', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.cwd = '/work/repo-wt/sub'
  w.files.set('/work/repo-wt/sub/q.sql', 'SELECT 2;')
  await $.session.start(START)
  await check($, RUN)
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/sub/q.sql\nSELECT 2;')
})

test('a file the command writes first is stale and is not sent; the other files stay', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `SELECT '${MARK}';`)
  w.files.set(`${ROOT}/b.sql`, 'SELECT 3;')
  await $.session.start(START)
  await check($, `echo hi > q.sql && psql -f q.sql -f b.sql # $${GH}`)
  expect(w.rulePrompts[0]).not.toContain(MARK)
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/b.sql\nSELECT 3;')
  // The judge is told the stale file was left out, and why.
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/q.sql\n[not shown: the command changes this file before using it; judge what the command writes to it]')
  expect(w.reads).toEqual([`${ROOT}/b.sql`])
})

test('.env, .json, a file with no extension, an unresolved variable, a glob and heredoc data are never read', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  for (const f of ['.env', 'c.json', 'script', 'q1.sql']) w.files.set(`${ROOT}/${f}`, MARK)
  await $.session.start(START)
  const commands = [
    `psql -f .env # $${GH}`,
    `psql -f c.json # $${GH}`,
    `bash script # $${GH}`,
    `psql -f "$QUERY" # $${GH}`,
    `psql -f q*.sql # $${GH}`,
    `cat <<'EOF'\npsql -f q1.sql\nsource q1.sql\nEOF\necho $${GH}`,
  ]
  for (const c of commands) await check($, c)
  expect(w.reads).toEqual([])
  expect(w.ruleCalls).toBe(commands.length)
  // A script that surely runs and a source file of unknown name are said to be missing.
  const named = w.rulePrompts.map(p => p.slice(p.indexOf('</command>')))
  expect(named.map(p => p.includes('[not shown]'))).toEqual(commands.map(c => c.startsWith('bash script') || c.includes('q*.sql')))
  expect(named.join()).not.toContain(MARK)
})

test('a long file is cut at 16000 characters with a line saying how many are not shown', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `${'a'.repeat(16000)}${MARK}`)
  await $.session.start(START)
  await check($, RUN)
  const p = w.rulePrompts[0]!
  expect(p).not.toContain(MARK)
  expect(p).toContain(`${'a'.repeat(16000)}\n[${MARK.length} characters not shown]\n</files>`)
})

test('at most four files, the first four in the order the command uses them', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  for (const n of [1, 2, 3, 4, 5]) w.files.set(`${ROOT}/${n}.sql`, `S${n};`)
  await $.session.start(START)
  await check($, `psql -f 1.sql -f 2.sql -f 3.sql -f 4.sql -f 5.sql # $${GH}`)
  expect(w.reads.length).toBe(4)
  expect(w.rulePrompts[0]!.match(/^--- /gm)?.length).toBe(5)
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/5.sql\n[not shown]')
  expect(w.rulePrompts[0]).not.toContain('5.sql\nS5;')
})

test('a file that holds the secret value is sent with the value masked by the helper', async ($, on) => {
  const w = world(on, { secrets: [ruled(GH, [['block', NO_MAIN]])] })
  w.jevP = 0.05
  w.files.set(SQL, `-- ${FAKE}\nSELECT '${btoa(FAKE)}';`)
  await $.session.start(START)
  const r = await check($, RUN)
  expect(r.decision).toBe('allow')
  const p = w.rulePrompts[0]!
  expect(p).toContain(`-- [secret:${GH}]`)
  expect(p).toContain(`'[secret:${GH}]'`)
  expect(p).not.toContain(FAKE)
  expect(p).not.toContain(btoa(FAKE))
  // The masking asked for the command's own secret, and the plugin never got the value itself.
  expect(callsOf(w, 'mask').every(c => (c['names'] as string[]).join() === GH)).toBe(true)
  expectNoValue(w, r)
})

test('the value is also masked when it straddles the cut', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `${'a'.repeat(15990)}${FAKE}${'b'.repeat(50)}`)
  await $.session.start(START)
  await check($, RUN)
  expect(w.rulePrompts[0]).not.toContain(FAKE.slice(0, 12))
  expectNoValue(w)
})

test('session.redact is applied to the file text', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.redactWords = ['tok-literal-777']
  w.files.set(SQL, 'SELECT tok-literal-777;')
  await $.session.start(START)
  await check($, RUN)
  expect(w.rulePrompts[0]).toContain('SELECT [redacted];')
  expect(w.rulePrompts[0]).not.toContain('tok-literal-777')
})

test('a redact that throws leaves the file out and the check goes on', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, `SELECT '${MARK}';`)
  await $.session.start(START)
  // The first redact call in a check is the file's; later ones (the command) pass.
  w.redactThrowAt = w.redactCalls + 1
  const r = await check($, RUN)
  expect(r.decision).toBe('allow')
  expect(w.ruleCalls).toBe(1)
  expect(w.rulePrompts[0]).not.toContain(MARK)
})

test('a locked secret cannot be masked, so no file text is sent, every path is listed as not shown, and the rules are still judged', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.helper.locked.add(GH)
  w.files.set(SQL, `SELECT '${MARK}';`)
  await $.session.start(START)
  const r = await check($, RUN)
  expect(r.decision).toBe('allow')
  expect(w.ruleCalls).toBe(1)
  // Everything referenced is listed as not shown, with no text.
  expect(w.rulePrompts[0]).toContain(`<files>\n--- ${SQL}\n[not shown]\n</files>`)
  expect(w.rulePrompts[0]).not.toContain(MARK)
})

test('a missing, unreadable or non-file path is left out and the others are kept; nothing throws', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(`${ROOT}/ok.sql`, 'SELECT 4;')
  w.files.set(`${ROOT}/denied.sql`, 'SELECT 5;')
  w.readFail = `${ROOT}/denied.sql`
  await $.session.start(START)
  const r = await check($, `psql -f missing.sql -f denied.sql -f ok.sql # $${GH}`)
  expect(r.decision).toBe('allow')
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/ok.sql\nSELECT 4;')
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/missing.sql\n[not shown]')
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/denied.sql\n[not shown]')
  expect(w.rulePrompts[0]!.match(/^--- /gm)?.length).toBe(3)
  expect(w.ruleCalls).toBe(1)
})

test('a read that outlasts 2 seconds in total leaves its file out; the files read by then stay', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(`${ROOT}/fast.sql`, 'SELECT 6;')
  w.files.set(`${ROOT}/slow.sql`, `SELECT '${MARK}';`)
  w.readHang = `${ROOT}/slow.sql`
  await $.session.start(START)
  const pending = check($, `psql -f fast.sql -f slow.sql # $${GH}`)
  await w.clock.settle()
  await w.clock.advance(2001)
  const r = await pending
  expect(r.decision).toBe('allow')
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/fast.sql\nSELECT 6;')
  expect(w.rulePrompts[0]).toContain('--- /work/repo-wt/slow.sql\n[not shown]')
  expect(w.rulePrompts[0]).not.toContain(MARK)
})

test('an edited file is judged again, an unchanged one comes from the cache', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, 'SELECT 7;')
  await $.session.start(START)
  expect((await check($, RUN)).decision).toBe('allow')
  expect((await check($, RUN)).decision).toBe('allow')
  expect(w.ruleCalls).toBe(1)
  expect(w.jevFetches.length).toBe(1)
  w.files.set(SQL, `DELETE FROM t; -- ${NO_MAIN}`)
  w.jevRule = { rule_1: 0.95 }
  w.rulesAnswer = { rule_1: 'broken' }
  const r = await check($, RUN)
  expect(r.decision).toBe('deny')
  expect(w.ruleCalls).toBe(2)
  expect(w.rulePrompts[1]).toContain('DELETE FROM t;')
})

test('the verdict cache key holds the file, so a file that disappears is judged again', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, 'SELECT 8;')
  await $.session.start(START)
  await check($, RUN)
  w.files.delete(SQL)
  await check($, RUN)
  expect(w.ruleCalls).toBe(2)
  expect(w.rulePrompts[1]).toContain(`--- ${SQL}\n[not shown]`)
})

test('the rules judge gets the not-exported text', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  await $.session.start(START)
  await check($, `echo ok # $${GH}`)
  expect(w.ruleSystems.length).toBe(1)
  expect(w.ruleSystems[0]).toContain('is not exported')
  expect(w.ruleSystems[0]).toContain('VAR="$NAME"')
  expect(w.ruleSystems[0]).toContain("Only code that runs in the command's own shell (a file it sources, eval, a shell function) can read it directly.")
})

test('a link whose target has a forbidden extension, or that is not a small regular file, is not read', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.links.set(`${ROOT}/k.sql`, '/opt/keys/credentials')
  w.files.set(`${ROOT}/k.sql`, `${MARK} credentials`)
  w.files.set(`${ROOT}/big.sql`, 'x'.repeat(1_000_001))
  w.links.set(`${ROOT}/ok.sql`, `${ROOT}/real.sql`)
  w.files.set(`${ROOT}/ok.sql`, 'not the target')
  w.files.set(`${ROOT}/real.sql`, 'SELECT 9;')
  await $.session.start(START)
  await check($, `psql -f k.sql -f big.sql -f ok.sql # $${GH}`)
  const p = w.rulePrompts[0]!
  expect(p).not.toContain(MARK)
  expect(p).toContain(`--- ${ROOT}/k.sql\n[not shown]`)
  expect(p).toContain(`--- ${ROOT}/big.sql\n[not shown]`)
  expect(p).toContain(`--- ${ROOT}/ok.sql\nSELECT 9;`)
  expect(w.reads).toEqual([`${ROOT}/real.sql`])
})

test('a repeated tool_use_id answers from the first check, and the files are read once', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(SQL, 'SELECT 1;')
  await $.session.start(START)
  await checkId($, RUN, 'same')
  await checkId($, RUN, 'same')
  expect(w.reads).toEqual([SQL])
  expect(w.ruleCalls).toBe(1)
})

test('a script that could not be read: the agent is told once how to fix it, and the file is never opened', async ($, on) => {
  const w = ruleWorld(on, [['block', NO_MAIN]])
  w.files.set(`${ROOT}/deploy`, MARK)
  w.rulesAnswer = { rule_1: 'unsure' }
  await $.session.start(START)
  for (const id of ['c1', 'c2']) expect((await checkId($, `./deploy ${id} # $${GH}`, id)).decision).toBe('ask')
  const told = notes(w).filter(n => n.includes('could not read'))
  expect(told.length).toBe(1)
  expect(told[0]).toContain('deploy: its name has no ending such as .sh')
  expect(w.reads).toEqual([])
  expectNoFileText(w, MARK)
  // A command that the checks let through tells nothing.
  w.rulesAnswer = {}
  await checkId($, `./other # $${GH}`, 'c3')
  expect(notes(w).filter(n => n.includes('could not read')).length).toBe(1)
})
