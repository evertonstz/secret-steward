import { expect, test } from 'claude-code/testing'

import { NOT_SHOWN, planFiles, referencedFiles, selectFiles, UNRESOLVED } from '../hooks/lib/files.js'

const HOME = '/fake/user'
const CWD = '/work/proj'
const refs = (command: string) => referencedFiles(command, CWD, HOME)
const unresolved = (command: string) => planFiles(command, CWD, HOME).filter(e => e.use === 'unresolved').length

test('a cd with two arguments leaves the folder unknown', () => {
  expect(refs('cd a b && psql -f q.sql')).toEqual([])
  expect(refs('cd a && psql -f q.sql')).toEqual([`${CWD}/a/q.sql`])
})

test("an escaped quote inside $'...' does not end it, and $' inside double quotes starts nothing", () => {
  expect(refs("echo $'it\\'s; psql -f no.sql' && psql -f q.sql")).toEqual([`${CWD}/q.sql`])
  expect(refs("echo $(printf $'\\')' ) && psql -f q.sql")).toEqual([`${CWD}/q.sql`])
  expect(refs('echo "cost: $\'" && psql -f q.sql')).toEqual([`${CWD}/q.sql`])
})

test('ditto and other programs that write a file make it stale', () => {
  const writes = ['ditto new.sh x.sh', 'scp host:new.sh x.sh', 'sort new.sh | sponge x.sh', 'truncate -s 0 x.sh', 'ed x.sh < edits', 'ex -s x.sh', 'gsed -i s/a/b/ x.sh', 'gcp new.sh x.sh', 'openssl enc -d -in new -out x.sh']
  const plans = writes.map(c => [c, planFiles(`${c}; bash x.sh`, CWD, HOME).find(e => e.path === `${CWD}/x.sh`)?.use])
  expect(plans).toEqual(writes.map(c => [c, 'stale']))
})

test('a script that cannot be resolved gives one entry that says so, and only then', () => {
  const unknown = ['bash -o errexit x.sh', 'python3 -W ignore x.py', "eval 'bash ./x'", 'eval "$(cat x)"', 'bash ./x', 'source .env', '. "$DIR/x.sh"', 'cd a b && psql -f q.sql', 'psql -f "$DIR/q.sql"', 'bash -c "$CODE"', `echo ${'x'.repeat(20_000)}`, 'bash ./x; bash ./y']
  expect(unknown.map(c => [c, unresolved(c)])).toEqual(unknown.map(c => [c, 1]))
  const known = ['bash x.sh', 'bash -e x.sh', 'psql -f q.sql', 'git push', "bash -c 'echo hi'", 'python3 -c "print(1)"', 'python3 -m json.tool', 'node', 'cat x.sh | bash', "eval 'echo hi'"]
  expect(known.map(c => [c, unresolved(c)])).toEqual(known.map(c => [c, 0]))
})

test('the code given to bash -c and eval is read like the command', () => {
  expect(refs("bash -c '. ./x.sh'")).toEqual([`${CWD}/x.sh`])
  expect(refs("eval 'bash x.sh'")).toEqual([`${CWD}/x.sh`])
  expect(refs("bash -lc 'cd sub && bash x.sh'; bash y.sh")).toEqual([`${CWD}/sub/x.sh`, `${CWD}/y.sh`])
})

test('the unresolved script reaches the judge as one entry that is not shown, also when other paths fill the list', () => {
  const many = Array.from({ length: 14 }, (_, i) => `bash f${i}.sh`).join('; ')
  const sent = selectFiles(`${many}; bash ./x`, CWD, HOME, [])
  expect(sent.filter(f => f.path === UNRESOLVED)).toEqual([{ path: UNRESOLVED, text: NOT_SHOWN }])
})

test('eval inside eval is followed a few levels and then given up, so a long one cannot hold the session up', () => {
  const t0 = Date.now()
  expect(unresolved('eval '.repeat(3_900))).toBe(1)
  expect(Date.now() - t0).toBeLessThan(500)
  expect(refs("eval eval 'bash x.sh'")).toEqual([`${CWD}/x.sh`])
})

test('a wrapper flag that takes a value does not hide the script', () => {
  for (const c of ['env -u A bash x.sh', 'sudo -u bob bash x.sh']) expect([c, refs(c)]).toEqual([c, [`${CWD}/x.sh`]])
})
