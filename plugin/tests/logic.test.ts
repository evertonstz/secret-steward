// The pure parts in `hooks/lib`.
import { expect, test } from 'claude-code/testing'
import { COMMANDS, HELP, OLD_NAMES, parseCommand, showSetting } from '../hooks/lib/command.js'
import { checkDescription } from '../hooks/lib/describe.js'
import { HELPER, KEYCHAIN_READ, listingOf, mentionsHelper, parseAnswer, PROTOCOL, secretOf, shellQuote, tooOld, unwrapCommand, usedAsVariable, wrapCommand } from '../hooks/lib/helper.js'
import { findNames, isName } from '../hooks/lib/names.js'
import { checkPrograms, type Grant, isUsable, isWeaker, pathCovers, type Secret, stricter, usable, widensPrograms, type Workspace } from '../hooks/lib/registry.js'
import { changeNote, LIST_HINT } from '../hooks/lib/changes.js'
import { listRows, listText } from '../hooks/lib/list.js'
import { checkRule, checkSuggested, fingerprint, RULES_GUIDE, RULES_MAX, staleNote } from '../hooks/lib/rules.js'
import { promptSection, secretLines, TOOL_DESCRIPTION, TOOLS, usedLine } from '../hooks/lib/text.js'

const secret = (name: string, home: string): Secret => ({ name, base: name.slice(0, -7), description: 'd', home, createdAt: 1, by: 'agent', describedBy: 'agent', level: 'open', rules: [], programs: [], locks: [] })

const WS: Workspace = { root: '/w/repo-wt', mainRoot: '/w/repo' }

const CN = 'GH_TOKEN_x7k2p9'

const TICKET = '0123456789abcdef0123456789abcdef'

const wrapRun = (command: string, over: Partial<{ root: string; main: string | null; names: string[] }> = {}) =>
  wrapCommand({ ticket: TICKET, names: over.names ?? ['A_KEY_aaaaaa', 'B_KEY_bbbbbb'], root: over.root ?? '/work/repo', main: over.main === undefined ? null : over.main, command })

test('findNames lists each secret-shaped name once, in order, and skips near misses', () => {
  const text = 'echo "$GH_TOKEN_x7k2p9" && curl -H "${AWS_KEY_a1b2c3}" $GH_TOKEN_x7k2p9 GH_TOKEN GH_TOKEN_toolong9 gh_token_x7k2p9'
  expect(findNames(text)).toEqual(['GH_TOKEN_x7k2p9', 'AWS_KEY_a1b2c3'])
  expect(findNames('ls -la')).toEqual([])
  expect(isName('GH_TOKEN_x7k2p9')).toBe(true)
  expect(isName('GH_TOKEN')).toBe(false)
})

test('checkDescription accepts one plain line and trims it', () => {
  expect(checkDescription('  GitHub token for the plugins repo  ')).toEqual({ text: 'GitHub token for the plugins repo' })
})

test('checkDescription refuses empty, too long, multi-line and key-like text', () => {
  expect(checkDescription('')).toHaveProperty('error')
  expect(checkDescription('   ')).toHaveProperty('error')
  expect(checkDescription(42)).toHaveProperty('error')
  expect(checkDescription('word '.repeat(32).trim())).toHaveProperty('text')
  expect(checkDescription('x'.repeat(161))).toHaveProperty('error')
  expect(checkDescription('line one\nline two')).toHaveProperty('error')
  expect(checkDescription(`token ghp_${'a1B2'.repeat(9)}`)).toHaveProperty('error')
  expect(checkDescription(`key sk-${'a1B2'.repeat(6)}`)).toHaveProperty('error')
  expect(checkDescription('AKIAIOSFODNN7EXAMPLE for aws')).toHaveProperty('error')
  expect(checkDescription(`value ${'0123456789abcdef'.repeat(2)}`)).toHaveProperty('error')
})

test('pathCovers: equal, child, sibling prefix and trailing slash', () => {
  expect(pathCovers('/a/foo', '/a/foo')).toBe(true)
  expect(pathCovers('/a/foo', '/a/foo/sub/dir')).toBe(true)
  expect(pathCovers('/a/foo', '/a/foobar')).toBe(false)
  expect(pathCovers('/a/foo/', '/a/foo')).toBe(true)
  expect(pathCovers('/a/foo', '/a/foo/')).toBe(true)
  expect(pathCovers('/a/foo', '/a')).toBe(false)
  expect(pathCovers('/', '/a')).toBe(true)
})

test('isUsable: home, path grant, repo grant and none', () => {
  expect(isUsable(secret('A_aaaaaa', '/w/repo-wt'), [], WS)).toBe(true)
  expect(isUsable(secret('A_aaaaaa', '/w/repo-wt/sub'), [], { root: '/w/repo-wt/sub/deep', mainRoot: null })).toBe(true)
  const other = secret('A_aaaaaa', '/x/other')
  expect(isUsable(other, [], WS)).toBe(false)
  const path: Grant = { name: 'A_aaaaaa', key: '/w', kind: 'path', at: 1 }
  expect(isUsable(other, [path], WS)).toBe(true)
  const repo: Grant = { name: 'A_aaaaaa', key: '/w/repo', kind: 'repo', at: 1 }
  expect(isUsable(other, [repo], WS)).toBe(true)
  expect(isUsable(other, [repo], { root: '/w/repo-wt', mainRoot: null })).toBe(false)
  expect(isUsable(other, [{ ...repo, key: '/w/else' }], WS)).toBe(false)
  expect(isUsable(other, [{ ...path, name: 'B_bbbbbb' }], WS)).toBe(false)
  expect(usable([other, secret('C_cccccc', '/w/repo-wt')], [], WS).map(s => s.name)).toEqual(['C_cccccc'])
})

test('parseCommand reads each subcommand', () => {
  expect(parseCommand('add GITHUB_TOKEN token for the repo')).toEqual({ kind: 'add', base: 'GITHUB_TOKEN', description: 'token for the repo' })
  expect(parseCommand('add GITHUB_TOKEN')).toEqual({ kind: 'add', base: 'GITHUB_TOKEN', description: '' })
  expect(parseCommand('list')).toEqual({ kind: 'list' })
  expect(parseCommand('grant A_aaaaaa')).toEqual({ kind: 'grant', name: 'A_aaaaaa', repo: false })
  expect(parseCommand('grant A_aaaaaa repo')).toEqual({ kind: 'grant', name: 'A_aaaaaa', repo: true })
  expect(parseCommand('revoke A_aaaaaa')).toEqual({ kind: 'revoke', name: 'A_aaaaaa' })
  expect(parseCommand('rm A_aaaaaa')).toEqual({ kind: 'rm', name: 'A_aaaaaa' })
  expect(parseCommand('edit A_aaaaaa token for the repo')).toEqual({ kind: 'edit', name: 'A_aaaaaa', description: 'token for the repo' })
  expect(parseCommand('set A_aaaaaa')).toEqual({ kind: 'set', name: 'A_aaaaaa' })
  expect(parseCommand('setup')).toEqual({ kind: 'help' })
  expect(parseCommand('log')).toEqual({ kind: 'log' })
  expect(parseCommand('')).toEqual({ kind: 'window' })
  expect(parseCommand('frobnicate')).toEqual({ kind: 'help' })
})

test('parseCommand reports a missing or malformed argument', () => {
  expect(parseCommand('add')).toHaveProperty('error')
  expect(parseCommand('grant')).toHaveProperty('error')
  expect(parseCommand('grant not-a-name')).toHaveProperty('error')
  expect(parseCommand('rm')).toHaveProperty('error')
  expect(parseCommand('revoke bad')).toHaveProperty('error')
  expect(parseCommand('checker add x')).toHaveProperty('error')
  expect(parseCommand('edit')).toHaveProperty('error')
  expect(parseCommand('edit A_aaaaaa')).toHaveProperty('error')
  expect(parseCommand('edit bad some text')).toHaveProperty('error')
  expect(parseCommand('set')).toHaveProperty('error')
  expect(parseCommand('set bad')).toHaveProperty('error')
})

test('the prompt section lists usable secrets and the rules, or says there are none', () => {
  const some = promptSection([{ name: 'GH_TOKEN_x7k2p9', description: 'GitHub token for gh', rules: [], level: 'open', programs: [] }])
  expect(some).toContain('- GH_TOKEN_x7k2p9: GitHub token for gh')
  expect(some).toContain('$NAME')
  expect(some).toContain('- If you need a credential not listed here, call list_secrets: it may exist in another folder (then request_grant). Otherwise call request_secret. Do not ask the person to paste it into the chat.')
  expect(promptSection([])).toContain('No secrets')
  expect(promptSection([])).toContain('list_secrets')
})

test('the five tools are named, described and schema-closed, and say what asks the person', () => {
  expect(TOOLS.map(t => t.name)).toEqual(['request_secret', 'list_secrets', 'update_secret', 'remove_secret', 'request_grant', 'add_rule'])
  for (const t of TOOLS) {
    expect(t.inputSchema['additionalProperties']).toBe(false)
    expect(t.description).toContain('never')
  }
  const by = (n: string) => TOOLS.find(t => t.name === n)!
  expect(by('list_secrets').description).toContain('never asks')
  for (const n of ['update_secret', 'remove_secret', 'request_grant']) expect(by(n).description).toContain('asks the person')
  expect(by('update_secret').inputSchema['required']).toEqual(['name'])
  expect(by('remove_secret').inputSchema['required']).toEqual(['name'])
  expect(by('request_grant').inputSchema['required']).toEqual(['name'])
  expect(by('list_secrets').inputSchema['required'] ?? []).toEqual([])
})

test('secretLines: usable and not usable, with the grant hint, and the empty store', () => {
  const mk = (name: string, description: string, home: string): Secret => ({ name, base: 'X', description, home, createdAt: 0, by: 'person', describedBy: 'person', level: 'open', rules: [], programs: [], locks: [] })
  const ws: Workspace = { root: '/work/a', mainRoot: null }
  const text = secretLines([mk('GH_TOKEN_x7k2p9', 'GitHub token', '/work/a'), mk('AWS_KEY_a1b2c3', 'AWS key', '/else')], [], ws)
  expect(text).toBe(
    'GH_TOKEN_x7k2p9: GitHub token (usable here)\n  level: no prompt\nAWS_KEY_a1b2c3: AWS key (not usable here; added in /else; call request_grant to use it)\n  level: no prompt',
  )
  expect(secretLines([], [], ws)).toBe('No secrets are stored yet.')
})

test('the tool description teaches the description rule and the wait', () => {
  expect(TOOL_DESCRIPTION).toContain('160')
  expect(TOOL_DESCRIPTION).toContain('closes after a minute without activity')
  expect(TOOL_DESCRIPTION).toContain('$NAME')
})

test('changeNote: one delta per note, always ending with the list_secrets hint', () => {
  const notes = [
    changeNote({ kind: 'added', name: 'N_aaaaaa', description: 'a key' }),
    changeNote({ kind: 'updated', name: 'N_aaaaaa', description: true, value: false }),
    changeNote({ kind: 'updated', name: 'N_aaaaaa', description: false, value: true }),
    changeNote({ kind: 'updated', name: 'N_aaaaaa', description: true, value: true }),
    changeNote({ kind: 'removed', name: 'N_aaaaaa' }),
    changeNote({ kind: 'granted', name: 'N_aaaaaa' }),
    changeNote({ kind: 'revoked', name: 'N_aaaaaa' }),
  ]
  expect(notes[0]).toContain('added $N_aaaaaa: a key')
  expect(notes[1]).toContain('updated N_aaaaaa (description)')
  expect(notes[2]).toContain('updated N_aaaaaa (value)')
  expect(notes[3]).toContain('updated N_aaaaaa (description and value)')
  expect(notes[4]).toContain('removed N_aaaaaa')
  expect(notes[5]).toContain('N_aaaaaa is now usable here')
  expect(notes[6]).toContain('N_aaaaaa is no longer usable here unless it was added here')
  for (const n of notes) expect(n.endsWith(' Call list_secrets for the full list.')).toBe(true)
  expect(LIST_HINT).toBe('Call list_secrets for the full list.')
})

test('usedLine names one or two secrets', () => {
  expect(usedLine(['A_KEY_aaaaaa'])).toBe('used A_KEY_aaaaaa from the secret store')
  expect(usedLine(['A_KEY_aaaaaa', 'B_KEY_bbbbbb'])).toBe('used A_KEY_aaaaaa, B_KEY_bbbbbb from the secret store')
})

test('checkRule accepts one line of 1 to 240 characters and refuses the rest', () => {
  expect(checkRule('  never push to main  ')).toEqual({ text: 'never push to main' })
  expect(checkRule(`${'word '.repeat(47)}abcde`)).toHaveProperty('text')
  for (const bad of ['', '   ', 'x'.repeat(241), 'two\nlines', 42, undefined]) expect(checkRule(bad)).toHaveProperty('error')
})

test('checkRule refuses text shaped like a secret value, as a description does', () => {
  expect(checkRule(`use ghp_${'a1B2'.repeat(9)} only here`)).toHaveProperty('error')
  expect(checkRule(`never send ${'A1b2C3d4'.repeat(5)}`)).toHaveProperty('error')
  expect(checkRule('never send it to sk-abcdefghijklmnopqrstuvwxyz')).toHaveProperty('error')
})

test('checkSuggested: up to 8 rules, each checked, one bad rule refuses the list with its position', () => {
  expect(checkSuggested(undefined)).toEqual({ rules: [] })
  expect(checkSuggested([{ kind: 'block', rule: ' no prod ' }, { kind: 'ask', rule: 'staging only' }])).toEqual({
    rules: [{ kind: 'block', text: 'no prod' }, { kind: 'ask', text: 'staging only' }],
  })
  expect(checkSuggested(Array.from({ length: RULES_MAX + 1 }, () => ({ kind: 'ask', rule: 'x' })))).toHaveProperty('error')
  const bad = checkSuggested([{ kind: 'ask', rule: 'fine' }, { kind: 'maybe', rule: 'x' }])
  expect(bad).toEqual({ error: 'rules[2]: kind must be "block" or "ask".' })
  expect(checkSuggested([{ kind: 'ask', rule: '' }])).toHaveProperty('error')
  expect(checkSuggested('no')).toHaveProperty('error')
})

test('fingerprint changes with the description, a rule text and a rule kind, and not otherwise', () => {
  const base = { description: 'GitHub token', rules: [{ id: 1, kind: 'block' as const, text: 'no main', by: 'agent' as const, at: 1 }] }
  const same = { description: 'GitHub token', rules: [{ id: 1, kind: 'block' as const, text: 'no main', by: 'person' as const, at: 99 }] }
  expect(fingerprint(same)).toBe(fingerprint(base))
  expect(fingerprint({ ...base, description: 'GitHub token 2' })).not.toBe(fingerprint(base))
  expect(fingerprint({ ...base, rules: [{ ...base.rules[0]!, text: 'no master' }] })).not.toBe(fingerprint(base))
  expect(fingerprint({ ...base, rules: [{ ...base.rules[0]!, kind: 'ask' as const }] })).not.toBe(fingerprint(base))
})

test('staleNote and secretLines show the rules; the prompt section tells a refusal is to be followed', () => {
  const s: Secret = { name: 'GH_TOKEN_x7k2p9', base: 'GH_TOKEN', description: 'GitHub', home: '/h', createdAt: 0, by: 'person', describedBy: 'person', level: 'open', programs: [], locks: [], rules: [{ id: 2, kind: 'ask', text: 'staging only', by: 'agent', at: 1 }] }
  expect(staleNote(s)).toContain('2 (ask) "staging only"')
  expect(staleNote({ ...s, rules: [] })).toContain('no rules')
  expect(secretLines([s], [], { root: '/h', mainRoot: null })).toBe('GH_TOKEN_x7k2p9: GitHub (usable here)\n  level: no prompt\n  rule 2 (ask): staging only')
  const section = promptSection([s])
  expect(section).toContain('  rule 2 (ask): staging only')
  expect(section).toContain('do not work around it')
})

test('parseCommand: the rule forms, rules and allow', () => {
  const N = 'GH_TOKEN_x7k2p9'
  expect(parseCommand(`rules ${N}`)).toEqual({ kind: 'rules', name: N })
  expect(parseCommand(`rule add ${N} block never push to main`)).toEqual({ kind: 'rule-add', name: N, rule: 'block', text: 'never push to main' })
  expect(parseCommand(`rule add ${N} ask staging only`)).toEqual({ kind: 'rule-add', name: N, rule: 'ask', text: 'staging only' })
  expect(parseCommand(`rule kind ${N} 2 ask`)).toEqual({ kind: 'rule-kind', name: N, id: 2, rule: 'ask' })
  expect(parseCommand(`rule rm ${N} 3`)).toEqual({ kind: 'rule-rm', name: N, id: 3 })
  expect(parseCommand('allow-refused')).toEqual({ kind: 'allow' })
  expect(parseCommand('run-once')).toEqual({ kind: 'allow' })
  for (const bad of ['rules', 'rules lower', 'rule', `rule add ${N}`, `rule add ${N} maybe text`, `rule add ${N} block`, `rule kind ${N} 0 ask`, `rule kind ${N} 1 maybe`, `rule rm ${N}`, `rule rm ${N} x`, 'rule add bad block x', `rule zap ${N} 1`]) {
    expect(parseCommand(bad).kind).toBe('error')
  }
})

test('changeNote for the rule deltas ends with the list_secrets pointer', () => {
  expect(changeNote({ kind: 'rule-added', name: 'A_B_cccccc', id: 2, rule: 'block', text: 'no main' })).toBe(`added block rule 2 to A_B_cccccc: no main. ${LIST_HINT}`)
  expect(changeNote({ kind: 'rule-kind', name: 'A_B_cccccc', id: 2, rule: 'ask' })).toContain('rule 2 of A_B_cccccc is now an ask rule')
  expect(changeNote({ kind: 'rule-removed', name: 'A_B_cccccc', id: 2 })).toContain('removed rule 2')
})

test('the tool descriptions: request_secret invites suggested rules, add_rule says it only adds, the description guide points to rules', () => {
  const by = (n: string) => TOOLS.find(t => t.name === n)!
  expect(by('request_secret').description).toContain('Suggest none when you have no reason to')
  expect(by('request_secret').description).toContain('earlier sessions')
  expect(by('add_rule').description).toContain('only add')
  expect(by('add_rule').inputSchema['required']).toEqual(['name', 'kind', 'rule'])
  expect(TOOL_DESCRIPTION).toContain('add_rule')
  expect(JSON.stringify(by('request_secret').inputSchema)).toContain('maxItems')
})

test('the rule error for a secret shape says a long unbroken word counts, and what to do', () => {
  const r = checkRule(`see https://example.com/${'a'.repeat(40)}/path`) as { error: string }
  expect(r.error).toContain('32')
  expect(r.error).toContain('unbroken')
  expect(r.error).toContain('shorten or split')
})

test('secretOf reads a rules field tolerantly: a non-array is none, a row without string text is dropped, an unknown kind is block', () => {
  const rulesIn = (rules: unknown) => secretOf({ name: CN, rules })!.rules
  expect(rulesIn(undefined)).toEqual([])
  expect(rulesIn('oops')).toEqual([])
  expect(rulesIn(null)).toEqual([])
  const got = rulesIn([{ id: 3, kind: 'ask', text: 'a', by: 'agent', at: 5 }, { kind: 'block' }, null, 5, { id: 'x', text: 7 }, { text: 'b', kind: 'weird' }])
  expect(got.map(r => [r.id, r.kind, r.text])).toEqual([[3, 'ask', 'a'], [6, 'block', 'b']])
})

test('the prompt section says the variable lives only in the command\'s own shell and how to pass it', () => {
  const p = promptSection([{ name: 'GH_TOKEN_x7k2p9', description: 'GitHub token for gh', rules: [], level: 'open', programs: [] }])
  expect(p).not.toContain('puts the value in the command environment')
  expect(p).toContain("only in the command's own shell")
  expect(p).toContain('does not see it in its environment')
  expect(p).toContain('VAR="$NAME" program')
  expect(p).toContain("bash -c '...'")
  expect(p).toContain('process.env or os.environ')
})

test('RULES_GUIDE and the two rule tools tell the model to write a rule narrowly and name what is fine', () => {
  const sentence = 'name what is fine as well as what is not'
  expect(RULES_GUIDE).toContain(sentence)
  expect(RULES_GUIDE).toContain('no plain SET or SET SESSION; SET LOCAL inside a transaction is fine')
  expect(RULES_GUIDE).toContain('"names of customers", not "name columns"')
  for (const name of ['add_rule', 'request_secret']) {
    expect(TOOLS.find(t => t.name === name)?.description).toContain(sentence)
  }
})

test('wrapCommand makes exactly the text of the protocol, and unwrapCommand reads it back', () => {
  const h = "'/Library/Application Support/secret-steward/bin/secret-steward'"
  expect(HELPER).toBe('/Library/Application Support/secret-steward/bin/secret-steward')
  expect(wrapRun('gh api user')).toBe(`${h} run --ticket ${TICKET} --names A_KEY_aaaaaa,B_KEY_bbbbbb --root /work/repo -- 'gh api user'; ss=$?; cd -- "$(${h} cwd ${TICKET})"; (exit $ss)`)
  expect(wrapRun('gh api user', { main: '/work/main' })).toContain('--root /work/repo --main /work/main -- ')
  const tricky = `echo 'it'"'"'s'\nsecond line # it's`
  const run = unwrapCommand(wrapRun(tricky, { main: '/w/main' }))
  expect(run).toEqual({ ticket: TICKET, names: ['A_KEY_aaaaaa', 'B_KEY_bbbbbb'], root: '/work/repo', main: '/w/main', command: tricky })
  expect(unwrapCommand(wrapRun('x', { root: '/work/my repo' }))?.root).toBe('/work/my repo')
  expect(wrapRun('x', { root: '/work/my repo' })).toContain("--root '/work/my repo' -- ")
  expect(shellQuote("a'b")).toBe("'a'\\''b'")
})

test('unwrapCommand accepts only the exact wrapper: nothing before or after, no early quote, a ticket of 32 hex characters', () => {
  const good = wrapRun('ls')
  expect(unwrapCommand(good)).toBeDefined()
  expect(unwrapCommand(`echo hi; ${good}`)).toBeUndefined()
  expect(unwrapCommand(`${good}; rm -rf x`)).toBeUndefined()
  expect(unwrapCommand(good.replace("-- 'ls'", "-- 'ls'; evil; 'x'"))).toBeUndefined()
  expect(unwrapCommand(good.replace(TICKET, 'XYZ'))).toBeUndefined()
  expect(unwrapCommand(good.replace(`cwd ${TICKET}`, `cwd ${'f'.repeat(32)}`))).toBeUndefined()
  expect(unwrapCommand('ls')).toBeUndefined()
})

test('parseAnswer reads one JSON answer tolerantly and turns anything else into an unavailable answer', () => {
  expect(parseAnswer('{"ok":true,"version":"0.1.0"}\n')).toEqual({ ok: true, version: '0.1.0' })
  expect(parseAnswer('warning\n{"ok":false,"error":"declined","message":"The person said no."}\n')).toEqual({ ok: false, error: 'declined', message: 'The person said no.' })
  expect(parseAnswer('{"ok":false,"error":"new_thing","message":" x "}')).toEqual({ ok: false, error: 'internal', message: 'x' })
  expect(parseAnswer('{"ok":false}')).toEqual({ ok: false, error: 'internal', message: 'The helper refused.' })
  for (const bad of ['', 'nope', '{', '[1]', '{"ok":"yes"}', '{"x":1}']) expect(parseAnswer(bad)).toMatchObject({ ok: false, error: 'unavailable', dead: true })
})

test('secretOf and listingOf read the helper\'s lists tolerantly; an unknown level is the strictest', () => {
  const s = secretOf({ name: 'A_KEY_aaaaaa', base: 'A_KEY', description: 'd', home: '/h', createdAt: 5, by: 'agent', describedBy: 'person', level: 'session', rules: [{ id: 2, kind: 'ask', text: 't', by: 'agent', at: 1 }, { nope: 1 }], programs: ['psql', 3], locks: ['mac'] })
  expect(s).toMatchObject({ name: 'A_KEY_aaaaaa', level: 'session', by: 'agent', describedBy: 'person', programs: ['psql'], locks: ['mac'], rules: [{ id: 2, kind: 'ask', text: 't', by: 'agent' }] })
  expect(secretOf({ name: 'B_KEY_bbbbbb', level: 'weird' })).toMatchObject({ level: 'always', rules: [], programs: [] })
  expect(secretOf({ description: 'no name' })).toBeUndefined()
  const l = listingOf({ ok: true, secrets: [{ name: 'A_KEY_aaaaaa' }, 7], grants: [{ name: 'A_KEY_aaaaaa', key: '/k', kind: 'repo', at: 1 }, { name: 1 }] })
  expect(l.secrets.length).toBe(1)
  expect(l.grants).toEqual([{ name: 'A_KEY_aaaaaa', key: '/k', kind: 'repo', at: 1 }])
  expect(listingOf({ ok: true })).toEqual({ secrets: [], grants: [] })
})

test('tooOld says which side must be updated; an answer without a number is an old helper\'s', () => {
  expect(tooOld({ protocol: PROTOCOL })).toBeUndefined()
  expect(tooOld({})).toBe('helper')
  expect(tooOld({ protocol: PROTOCOL + 1 })).toBe('plugin')
  expect(tooOld({ protocol: 0 })).toBe('helper')
  expect(tooOld({ protocol: 'x' })).toBe('helper')
})

test('mentionsHelper: the verbs and the path, not --version, status or a folder of the same name', () => {
  for (const c of ['secret-steward call', "secret-steward 'run' x", 'secret-steward   cwd t', 'secret-steward agent', 'secret-steward log', 'secret-steward setup', `"${HELPER}" status`, '/Library/Application\\ Support/secret-steward/bin/secret-steward', 'x /Library/Application%20Support/secret-steward/bin/x']) {
    expect(mentionsHelper(c)).toBe(true)
  }
  for (const c of ['secret-steward --version', 'secret-steward status', 'cd ~/Git/secret-steward && ls', 'git -C secret-steward\nrun']) expect(mentionsHelper(c)).toBe(false)
})

test('KEYCHAIN_READ also covers the helper\'s service name beside security, and usedAsVariable reads $NAME and ${NAME}', () => {
  expect(KEYCHAIN_READ.test('security find-generic-password -s secret-steward -w')).toBe(true)
  expect(KEYCHAIN_READ.test('security add-generic-password -s secret-steward')).toBe(true)
  expect(KEYCHAIN_READ.test('security list-keychains')).toBe(false)
  expect(KEYCHAIN_READ.test('cd secret-steward')).toBe(false)
  expect(usedAsVariable('echo $A_KEY_aaaaaa', 'A_KEY_aaaaaa')).toBe(true)
  expect(usedAsVariable('echo ${A_KEY_aaaaaa}', 'A_KEY_aaaaaa')).toBe(true)
  expect(usedAsVariable('echo A_KEY_aaaaaa', 'A_KEY_aaaaaa')).toBe(false)
  expect(usedAsVariable('echo $A_KEY_aaaaaab', 'A_KEY_aaaaaa')).toBe(false)
})

test('levels: order, stricter and weaker', () => {
  expect(stricter('open', 'session')).toBe('session')
  expect(stricter('always', 'open')).toBe('always')
  expect(isWeaker('always', 'session')).toBe(true)
  expect(isWeaker('open', 'always')).toBe(false)
  expect(isWeaker('session', 'session')).toBe(false)
})

test('checkPrograms: bare names and absolute paths, at most 8, no spaces, duplicates dropped', () => {
  expect(checkPrograms(undefined)).toEqual({ programs: [] })
  expect(checkPrograms(['psql', '/opt/homebrew/bin/pg_dump', 'psql'])).toEqual({ programs: ['psql', '/opt/homebrew/bin/pg_dump'] })
  for (const bad of ['psql', [1], ['psql -c'], ['a b'], ['./psql'], ['rel/psql'], ['/'], ['/a/../b'], ['/bin/'], ['-x'], ['']]) expect(checkPrograms(bad)).toHaveProperty('error')
  expect(checkPrograms(Array.from({ length: 9 }, (_, i) => `p${i}`))).toHaveProperty('error')
  expect(checkPrograms(Array.from({ length: 8 }, (_, i) => `p${i}`))).toHaveProperty('programs')
})

test('widensPrograms: any after a list, or a program outside it; narrowing never widens', () => {
  expect(widensPrograms([], ['psql'])).toBe(false)
  expect(widensPrograms(['psql'], [])).toBe(true)
  expect(widensPrograms(['psql'], ['psql', 'curl'])).toBe(true)
  expect(widensPrograms(['psql', 'curl'], ['curl'])).toBe(false)
  expect(widensPrograms(['psql'], ['psql'])).toBe(false)
})

test('parseCommand: level and programs, with the plain words', () => {
  const n = 'GH_TOKEN_x7k2p9'
  expect(parseCommand(`level ${n} open`)).toEqual({ kind: 'level', name: n, level: 'open' })
  expect(parseCommand(`level ${n} no-prompt`)).toEqual({ kind: 'level', name: n, level: 'open' })
  expect(parseCommand(`level ${n} once`)).toEqual({ kind: 'level', name: n, level: 'session' })
  expect(parseCommand(`level ${n} Always`)).toEqual({ kind: 'level', name: n, level: 'always' })
  expect(parseCommand(`level ${n} sometimes`).kind).toBe('error')
  expect(parseCommand(`level ${n}`)).toEqual({ kind: 'show', name: n, what: 'level' })
  expect(parseCommand(`programs ${n} psql /usr/bin/curl`)).toEqual({ kind: 'programs', name: n, programs: ['psql', '/usr/bin/curl'] })
  expect(parseCommand(`programs ${n} any`)).toEqual({ kind: 'programs', name: n, programs: [] })
  expect(parseCommand(`programs ${n}`)).toEqual({ kind: 'show', name: n, what: 'programs' })
  expect(parseCommand('programs').kind).toBe('error')
  expect(parseCommand(`programs ${n} ../x`).kind).toBe('error')
  expect(parseCommand('level nope open').kind).toBe('error')
})

test('a renamed command keeps its old name, and help shows only the new one', () => {
  for (const [old, now] of Object.entries(OLD_NAMES)) {
    expect(parseCommand(`${old} A_aaaaaa some words`)).toEqual(parseCommand(`${now} A_aaaaaa some words`))
    expect(parseCommand(old).kind).not.toBe('help')
    // Whole words: `allow` is the start of `allow-refused`.
    expect(HELP).not.toMatch(new RegExp(`/secret ${old}(?![\\w-])`))
  }
})

test('every command of the help is understood', () => {
  for (const { usage } of COMMANDS.flatMap(g => g.commands)) {
    const typed = usage.replace(/^\/secret ?/, '').replace('<BASE_NAME>', 'A').replace('<NAME>', 'A_aaaaaa').replace('<id>', '1').replace('no-prompt|once|always', 'once').replace('block|ask', 'ask').replace('<program>...', 'psql').replace('key <name>', 'key jev').replace(/ \[[a-z]+\]/, '').replace(/<[^>]+>/g, 'words')
    expect([usage, ['help', 'error'].includes(parseCommand(typed).kind)]).toEqual([usage, false])
  }
})

test('a level or programs command with only a name shows what is set and whole commands that change it', () => {
  const limited = showSetting({ name: 'N_aaaaaa', level: 'open', programs: ['psql'] }, 'programs')
  expect(limited).toContain('Only these programs may use N_aaaaaa: psql')
  expect(limited).toContain('/secret programs N_aaaaaa any: any program may use it')
  expect(showSetting({ name: 'N_aaaaaa', level: 'open', programs: [] }, 'programs')).not.toContain(' any: ')
  const level = showSetting({ name: 'N_aaaaaa', level: 'session', programs: [] }, 'level')
  expect(level).toContain('N_aaaaaa is at "once per session"')
  expect(level).toContain('/secret level N_aaaaaa no-prompt: ')
  expect(level).toContain('/secret level N_aaaaaa always: ')
  expect(level).not.toContain('/secret level N_aaaaaa once')
})

test('changeNote for a level and a program change; secretBrief and fingerprint carry the level and the programs', () => {
  expect(changeNote({ kind: 'updated', name: 'N_aaaaaa', description: true, value: false, level: 'always', programs: ['psql'] })).toBe(`updated N_aaaaaa (description, level: always ask and programs: psql). ${LIST_HINT}`)
  expect(changeNote({ kind: 'updated', name: 'N_aaaaaa', description: false, value: false, programs: [] })).toContain('programs: any')
  const s = { description: 'd', rules: [], level: 'open', programs: [] as string[] }
  expect(fingerprint({ ...s, level: 'always' })).not.toBe(fingerprint(s))
  expect(fingerprint({ ...s, programs: ['psql'] })).not.toBe(fingerprint(s))
})

test('the tools take level and programs, and the prompt section explains levels, the wait and the program list', () => {
  const by = (n: string) => TOOLS.find(t => t.name === n)!
  for (const n of ['request_secret', 'update_secret']) {
    const props = by(n).inputSchema['properties'] as Record<string, { enum?: string[]; maxItems?: number }>
    expect(props['level']!.enum).toEqual(['open', 'session', 'always'])
    expect(props['programs']!.maxItems).toBe(8)
  }
  expect(TOOL_DESCRIPTION).toContain('marked as yours')
  expect(by('update_secret').description).toContain('only a stricter one')
  const text = promptSection([])
  for (const part of ['fails after 1 minute', 'once per session', 'always ask', 'no prompt', 'plain call of one of those programs', 'no pipes']) expect(text).toContain(part)
  expect(TOOL_DESCRIPTION + by('remove_secret').description + text).not.toContain('Keychain item')
})

test('listRows: the rows hold the text of listText, whole and in order, with the tones that matter', () => {
  const s = (name: string, over: Partial<Secret>): Secret => ({ name, base: 'X', description: 'd', home: '/w', createdAt: 0, by: 'person', level: 'session', rules: [], programs: [], locks: [], ...over }) as Secret
  const ws: Workspace = { root: '/w', mainRoot: '/m' }
  const text = listText(
    {
      secrets: [
        s('A_KEY_abc123', { level: 'open', programs: ['psql', 'pg_dump'], description: 'one: two (added in x)', rules: [{ id: 1, kind: 'ask', text: 'a (b): c', by: 'person', at: 0 }, { id: 2, kind: 'block', text: 'no', by: 'person', at: 0 }] }),
        s('B_KEY_abc123', { level: 'always' }),
        s('C_KEY_abc123', { home: '/else' }),
        ...['D', 'E', 'F'].map(n => s(`${n}_KEY_abc123`, { home: '/else' })),
      ],
      grants: [
        { name: 'D_KEY_abc123', key: '/w', kind: 'path', at: 0 },
        { name: 'E_KEY_abc123', key: '/m', kind: 'repo', at: 0 },
        { name: 'F_KEY_abc123', key: '/', kind: 'path', at: 0 },
      ],
    },
    ws,
  )
  const rows = listRows(text)!
  expect(rows.map(r => ' '.repeat(r.indent) + r.parts.map(p => p.text).join('')).join('\n')).toBe(text)
  const tone = (word: string) => rows.flatMap(r => r.parts).find(p => p.text.includes(word))?.tone
  expect(text).toContain('\n    level: no prompt\n    only with: psql, pg_dump\n    rule 1')
  expect(tone('psql, pg_dump')).toBeUndefined()
  expect(tone('only with: ')).toBe('dim')
  // A list kept from 0.1.2 has both on one line.
  expect(listRows(text.replace('\n    only with', '; only with'))!.flatMap(r => r.parts).find(p => p.text === 'no prompt')?.tone).toBe('warn')
  expect(text).toContain('\n  D_KEY_abc123: allowed in this folder (/w)\n  E_KEY_abc123: allowed in all worktrees of this repo (/m)\n  F_KEY_abc123: allowed in a folder above this one (/)\n')
  expect(tone('allowed in this folder')).toBeUndefined()
  expect(tone(' (/w)')).toBe('dim')
  expect(tone('A_KEY')).toBe('name')
  expect(tone('C_KEY')).toBe('dim')
  expect(tone('no prompt')).toBe('warn')
  expect(tone('always ask')).toBe('good')
  expect(tone('(ask)')).toBe('warn')
  expect(tone('(block)')).toBe('bad')
  expect(tone('a (b): c')).toBeUndefined()
  expect(tone('one: two (added in x)')).toBeUndefined()
  expect(tone('Usable here:')).toBe('head')
  expect(listRows('Nothing changed.')).toBeUndefined()
})

test('promptSection: every session is told about other credentials in a response, also with no secret in the folder', () => {
  const text = promptSection([])
  expect(text).toContain('can hold other credentials')
  expect(text).toContain('do not print it or write it to a file unless the person asks')
  expect(text).toContain('prefer that to an argument')
})
