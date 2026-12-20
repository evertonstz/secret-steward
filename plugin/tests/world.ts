// The engine, the models and the helper, in memory, and the calls the tests make. One world per test.
import type { On } from 'claude-code'
import { expect, type MockClock, type MockSession, mock } from 'claude-code/testing'

import type { LogEntry } from '../hooks/lib/log.js'
import { DIGEST_SYSTEM } from '../hooks/lib/digest.js'
import { type ErrorCode, HELPER, type Request } from '../hooks/lib/helper.js'
import { RULES_SYSTEM } from '../hooks/lib/rules.js'
import type { Grant, Level, Rule, Secret } from '../hooks/lib/registry.js'

export const FAKE = 'fake-secret-value-123456'
export const GH = 'GH_TOKEN_x7k2p9'
export const AWS = 'AWS_KEY_a1b2c3'
export const ROOT = '/work/repo-wt'
export const MAIN = '/work/repo'
export const FAKE_NEW = 'brand-new-secret-value-987'
export const REQUEST = 'mcp__secret-steward__request_secret'
export const tool = (name: string) => `mcp__secret-steward__${name}`
export const START = { cwd: ROOT, surface: null, isInteractive: true } as const
export type Run = { argv: readonly string[]; stdin?: string; timeoutMs?: number }
export type HelperMode = 'ok' | 'missing' | 'unsigned-status' | 'unsigned-error' | 'protocol2' | 'garbage' | 'exit1'
/** The signed helper, in memory: the protocol of docs/protocol.md, with the failures a test needs. */
export type FakeHelper = {
  secrets: Secret[]
  grants: Grant[]
  /** The values the helper holds, by secret name. They never leave it except through `mask`. */
  values: Map<string, string>
  /** Secrets that are locked now: `mask` cannot cover them. */
  locked: Set<string>
  mode: HelperMode
  /** The protocol number `list` answers; undefined: a helper before 0.3.0, which says none. */
  listProtocol?: number
  /** The downloaded version that waits for setup, as `status` and `list` tell it. */
  update?: string
  /** Every request, in order. */
  calls: Record<string, unknown>[]
  warns: { ticket: string; warnings: string[] }[]
  /** What the helper's window does when it asks for a value. */
  typing: 'value' | 'declined' | 'timeout' | 'unavailable'
  typed: string
  /** Holds the window until released: a person who is still typing. */
  typeGate?: Promise<void>
  /** An op that answers with this error. */
  fail: Partial<Record<Request['op'], ErrorCode>>
  /** Runs while a request is handled: something else changing the helper's state meanwhile. */
  onCall?: (op: string) => void
}

export const stdoutOf = (value: unknown) => ({ exitCode: 0, stdout: JSON.stringify(value), stderr: '', isStdoutTruncated: false, isStderrTruncated: false })
export async function fakeHelper(w: World, stdin: string): Promise<ReturnType<typeof stdoutOf>> {
  const h = w.helper
  const req = JSON.parse(stdin) as Record<string, unknown> & { op: Request['op'] }
  h.calls.push(req)
  h.onCall?.(req.op)
  const error = (code: ErrorCode, message = `${code}.`) => stdoutOf({ ok: false, error: code, message })
  if (h.mode === 'missing') throw new Error('spawn failed: ENOENT')
  if (h.mode === 'garbage') return { ...stdoutOf(null), stdout: 'not json at all' }
  if (h.mode === 'exit1') return { ...stdoutOf(null), exitCode: 1, stdout: '', stderr: 'boom' }
  if (h.mode === 'unsigned-error' && req.op !== 'status') return error('unsigned')
  if (req.op === 'status') return stdoutOf({ ok: true, version: '0.1.0', protocol: h.mode === 'protocol2' ? 2 : 1, signed: h.mode !== 'unsigned-status', update: h.update })
  const failed = h.fail[req.op]
  if (failed !== undefined) return error(failed)
  const name = String(req.name ?? '')
  const find = () => h.secrets.find(s => s.name === name)
  const set = (next: Secret) => (h.secrets = h.secrets.map(s => (s.name === next.name ? next : s)))
  const by = (req['by'] === 'agent' ? 'agent' : 'person') as 'agent' | 'person'
  const ranks: Record<Level, number> = { open: 0, session: 1, always: 2 }
  switch (req.op) {
    case 'list':
      return stdoutOf({ ok: true, protocol: h.listProtocol, secrets: h.secrets, grants: h.grants, update: h.update })
    case 'add': {
      if (h.typing !== 'value') return error(h.typing === 'declined' ? 'declined' : h.typing === 'timeout' ? 'timeout' : 'unavailable')
      await h.typeGate
      const rules = (req['rules'] as { kind: Rule['kind']; text: string }[]).map((r, i) => ({ id: i + 1, kind: r.kind, text: r.text, by, at: 1 }))
      const secret: Secret = { name, base: String(req['base']), description: String(req['description']), home: String(req['home']), createdAt: 1, by, describedBy: by, level: req['level'] as Level, rules, programs: req['programs'] as string[], locks: ['mac'] }
      h.secrets = [...h.secrets, secret]
      h.values.set(name, h.typed)
      return stdoutOf({ ok: true, secret })
    }
    case 'set_value': {
      if (find() === undefined) return error('unknown_secret')
      if (h.typing !== 'value') return error(h.typing === 'declined' ? 'declined' : h.typing === 'timeout' ? 'timeout' : 'unavailable')
      await h.typeGate
      if (find() === undefined) return error('unknown_secret')
      h.values.set(name, h.typed)
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'edit': {
      const s = find()
      if (s === undefined) return error('unknown_secret')
      const level = req['level'] as Level | undefined
      const programs = req['programs'] as string[] | undefined
      const widens = programs !== undefined && s.programs.length > 0 && (programs.length === 0 || programs.some(p => !s.programs.includes(p)))
      if (by === 'agent' && (widens || (level !== undefined && ranks[level] < ranks[s.level]))) return error('not_allowed')
      set({ ...s, ...(req['description'] === undefined ? {} : { description: String(req['description']), describedBy: by }), ...(level === undefined ? {} : { level }), ...(programs === undefined ? {} : { programs }) })
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'rule_add': {
      const s = find()
      if (s === undefined) return error('unknown_secret')
      const id = s.rules.reduce((m, r) => Math.max(m, r.id), 0) + 1
      set({ ...s, rules: [...s.rules, { id, kind: req['kind'] as Rule['kind'], text: String(req['text']), by, at: 1 }] })
      return stdoutOf({ ok: true, secret: find(), id })
    }
    case 'rule_kind': {
      const s = find()
      if (s === undefined) return error('unknown_secret')
      const rule = s.rules.find(r => r.id === req['id'])
      if (rule === undefined) return error('invalid')
      if (by === 'agent' && rule.kind === 'block' && req['kind'] === 'ask') return error('not_allowed')
      set({ ...s, rules: s.rules.map(r => (r.id === req['id'] ? { ...r, kind: req['kind'] as Rule['kind'] } : r)) })
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'rule_remove': {
      const s = find()
      if (s === undefined) return error('unknown_secret')
      if (!s.rules.some(r => r.id === req['id'])) return error('invalid')
      if (by === 'agent') return error('not_allowed')
      set({ ...s, rules: s.rules.filter(r => r.id !== req['id']) })
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'grant': {
      if (find() === undefined) return error('unknown_secret')
      if (by === 'agent') return error('not_allowed')
      h.grants = [...h.grants, { name, key: String(req['key']), kind: req['kind'] as 'path' | 'repo', at: 1 }]
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'revoke': {
      if (find() === undefined) return error('unknown_secret')
      const ws = req['workspace'] as { root: string; mainRoot: string | null }
      h.grants = h.grants.filter(g => !(g.name === name && (g.kind === 'repo' ? g.key === ws.mainRoot : ws.root === g.key || ws.root.startsWith(`${g.key}/`))))
      return stdoutOf({ ok: true, secret: find() })
    }
    case 'remove': {
      if (find() === undefined) return error('unknown_secret')
      h.secrets = h.secrets.filter(s => s.name !== name)
      h.grants = h.grants.filter(g => g.name !== name)
      h.values.delete(name)
      return stdoutOf({ ok: true })
    }
    case 'warn':
      h.warns.push({ ticket: String(req['ticket']), warnings: req['warnings'] as string[] })
      return stdoutOf({ ok: true })
    case 'mask': {
      const names = req['names'] as string[]
      if (names.some(n => h.locked.has(n))) return stdoutOf({ ok: true, text: '', complete: false })
      let text = String(req['text'])
      for (const n of names) {
        const value = h.values.get(n)
        if (value !== undefined && value !== '') text = text.split(value).join(`[secret:${n}]`).split(btoa(value)).join(`[secret:${n}]`)
      }
      return stdoutOf({ ok: true, text, complete: true })
    }
  }
}

export type World = {
  clock: MockClock
  session: MockSession
  store: Map<string, unknown>
  /** The fake helper: it holds the secrets, grants and values, and answers `secret-steward call`. */
  helper: FakeHelper
  runs: Run[]
  /** What the bottom of tool.call saw for Bash: the command after our rewrite. */
  bash: { command: string; run_in_background?: boolean }[]
  /** Every wrapped Bash command the engine was asked to check, as the plugin left it, whether or not the checks let it run. */
  called: string[]
  /** Every Bash command the bottom of tool.check was asked about, in order (the plugin's own probe of a model command shows here). */
  checked: string[]
  /** The engine's verdict for one command, over `engineVerdict`. */
  engineOf?: (command: string) => 'allow' | 'ask' | 'deny'
  bashOut: { stdout: string; stderr: string; persistedOutputPath?: string }
  asks: { question: string; options: string[] }[]
  /** A label, `reject` (the dialog is dismissed) or `approve` (the second option: every dialog lists the safe one first). */
  askAnswer: string
  /** Answers for the next dialogs, one each, before `askAnswer` serves the rest (a request has two dialogs). */
  askQueue: string[]
  /** Runs while a dialog is shown: a stand-in for something else changing the store meanwhile. */
  onAsk?: () => void
  /** A store key whose write throws. */
  storeFailKey?: string
  jevP: number | 'error'
  jevFetches: string[]
  /** The whole body of each Jev request. */
  jevBodies: { model: string; state: unknown; questions: Record<string, unknown> }[]
  /** Jev's noul for `rule_N` questions, and the default for those not listed (clear: the rule is met). */
  jevRule: Record<string, number>
  jevRuleDefault: number
  /** Jev's `foreign_host`, when a test sets it apart from the other two. */
  jevForeign?: number
  /** The rules judge's answer: text, `error`, or a verdict per `rule_N` (the rest are ok). */
  rulesAnswer: string | 'error' | Record<string, string>
  rulePrompts: string[]
  ruleCalls: number
  ruleMaxTokens: number[]
  /** The next appends to the session throw. */
  appendFail: boolean
  haikuText: string | 'error'
  haikuPrompts: string[]
  haikuCalls: number
  /** The digest answer: text, `error` (unanswered), `throw` (the call throws) or `hang` (never settles). */
  digestText: string | 'error' | 'throw' | 'hang'
  /** Words the redact stand-in masks; it is the identity otherwise. */
  redactWords: string[]
  redactCalls: number
  /** The 1-based redact call that throws. */
  redactThrowAt?: number
  /** A pattern: a ui.log text that matches it throws. */
  logFail?: RegExp
  /** The answer of the Bash stand-in: a deny result. */
  bashDeny?: string
  digestPrompts: string[]
  digestMaxTokens: number[]
  bashError?: string
  readFail?: string
  /** The paths fs.read was asked for, in order. */
  reads: string[]
  /** A path whose read never settles. */
  readHang?: string
  /** A path that is a link: where it lands (`realPath`). */
  links: Map<string, string>
  /** The system prompt of every rules call. */
  ruleSystems: string[]
  /** The session's directory, as `$.session.cwd()` answers. */
  cwd: string
  /** The session's project root, as `$.session.root()` answers: `/cd` moves it. */
  root: string
  engineVerdict: 'allow' | 'deny' | 'ask'
  /** Every Monitor command that ran. */
  monitors: string[]
  /** What `$.settings.read` answers: the merge, or one source. */
  settings: Partial<Record<'merged' | 'user' | 'project' | 'local' | 'flag' | 'policy', object>>
  /** The key each Jev request carried. */
  jevKeys: string[]
  /** The main turn ids `$.turn.abort` was asked to end. */
  aborts: string[]
  abortFail: boolean
  /** The question each AskUserQuestion drawing reached the bottom of the render chain with. */
  drawnQuestions: string[]
  /** The `isExpanded` each ToolGroup drawing reached the bottom of the render chain with. */
  groupExpanded: boolean[]
  /** `$.ui.invalidate` calls that reached the bottom, and whether they throw. */
  invalidations: number
  invalidateFail: boolean
  /** Holds the approval dialog open until released, so a test can draw it. */
  askGate?: Promise<void>
  /** One gate per dialog, taken in order; the shared `askGate` serves the rest. */
  askGates?: Promise<void>[]
  /** A substring: a redact call whose text holds it throws. */
  redactThrowOn?: string
  toasts: string[]
  logs: string[]
  specs: { name: string; description: string; isDeferred?: boolean; inputSchema: Record<string, unknown> }[]
  commands: string[]
  files: Map<string, string>
  vcs: { root: string; mainRoot: string | null }
}

export const secret = (name: string, description: string, home = ROOT): Secret => ({ name, base: name.slice(0, -7), description, home, createdAt: 1, by: 'person', describedBy: 'person', level: 'open', rules: [], programs: [], locks: ['mac'] })
export const haikuJson = (label: string) => JSON.stringify({ sinks: [], case_for_other_label: 'x', label })
export const DIGEST_ANSWER = 'Does: lists the account through the GitHub API\nRisk: the token goes to a file that the agent can read'
export const answers = (p: number) => ({ prints: { noul: p }, writes_file: { noul: p }, foreign_host: { noul: p } })
export let waitClock: MockClock | undefined
/** `manual`: the test draws the rows itself, so no check lets the dialog's wait for them elapse. */
export const rowWait = { manual: false }
export let waitOwed: Promise<void> | undefined
export function world(on: On, seed: { secrets?: Secret[]; grants?: Grant[]; noKey?: boolean; brokenClock?: boolean } = {}): World {
  const w: World = {
    clock: undefined as never,
    session: undefined as never,
    // The store keeps only the decision log; the secrets and grants live in the helper (D63).
    store: new Map<string, unknown>(),
    helper: {
      secrets: seed.secrets ?? [secret(GH, 'GitHub token for gh'), secret(AWS, 'AWS key', '/elsewhere')],
      grants: seed.grants ?? [],
      values: new Map([[GH, FAKE]]),
      locked: new Set(),
      mode: 'ok',
      calls: [],
      warns: [],
      typing: 'value',
      typed: FAKE_NEW,
      fail: {},
    },
    runs: [],
    bash: [],
    called: [],
    checked: [],
    bashOut: { stdout: 'ok', stderr: '' },
    asks: [],
    askAnswer: 'approve',
    askQueue: [],
    jevP: 0.5,
    jevFetches: [],
    jevBodies: [],
    jevRule: {},
    jevRuleDefault: 0.05,
    rulesAnswer: {},
    rulePrompts: [],
    ruleCalls: 0,
    ruleMaxTokens: [],
    appendFail: false,
    haikuText: haikuJson('use'),
    haikuPrompts: [],
    haikuCalls: 0,
    digestText: DIGEST_ANSWER,
    digestPrompts: [],
    digestMaxTokens: [],
    redactWords: [],
    redactCalls: 0,
    engineVerdict: 'allow',
    monitors: [],
    settings: {},
    jevKeys: [],
    aborts: [],
    drawnQuestions: [],
    groupExpanded: [],
    invalidations: 0,
    invalidateFail: false,
    abortFail: false,
    toasts: [],
    logs: [],
    specs: [],
    commands: [],
    files: new Map(),
    reads: [],
    links: new Map(),
    ruleSystems: [],
    cwd: ROOT,
    root: ROOT,
    vcs: { root: ROOT, mainRoot: MAIN },
  }
  // The own dialog waits up to 300 ms for the box of its row: `checkOwn` and `request` let that wait elapse (unless a test sets `rowWait.manual`),
  // and a world with `brokenClock` has a clock whose waits throw.
  rowWait.manual = false
  waitOwed = undefined
  if (seed.brokenClock === true) {
    w.clock = { now: () => 0, advance: async () => {}, set: async () => {}, settle: async () => {}, sleep: async () => {} }
    on('clock.now', () => ({ value: 0 }))
    on('clock.sleep', () => {
      throw new Error('clock failed')
    })
    on('clock.after', () => ({ value: undefined }))
    on('clock.every', () => ({ value: undefined }))
    waitClock = undefined
  } else {
    const clock = mock.clock(on)
    waitClock = clock
    // A test that settles the clock after a check lets the check's 300 ms wait elapse first, so its dialog is open when it looks.
    w.clock = {
      ...clock,
      settle: async () => {
        await clock.settle()
        const owed = waitOwed
        waitOwed = undefined
        await owed
      },
    }
  }
  // The kit's session mock cannot fail an append, so the bottom of the chain is ours: it keeps the rows and can throw.
  const rows: unknown[] = []
  w.session = { appended: () => rows as never }
  on('session.append', (_, e, next) => {
    // A refused append resolves to { deny }, it does not throw.
    if (w.appendFail) return { deny: 'append failed' } as never
    rows.push(e)
    return next(e)
  })
  mock.env(on, seed.noKey !== true ? { TYPESAFE_API_KEY: 'test-key', HOME: '/fake/user' } : { HOME: '/fake/user' })
  on('store.get', (_, e) => ({ value: w.store.get(e.key) }))
  on('store.set', (_, e) => {
    if (e.key === w.storeFailKey) throw new Error('store write failed')
    w.store.set(e.key, e.value)
    return { value: undefined }
  })
  on('settings.read', (_, e) => ({ value: (e.source === undefined ? w.settings.merged : w.settings[e.source]) ?? {} }) as never)
  on('ui.log', (_, e) => {
    if (w.logFail?.test(e.text)) throw new Error('ui.log failed')
    w.logs.push(e.text)
    return { value: undefined }
  })
  on('ui.toast', (_, e) => {
    w.toasts.push(e.text)
    return { value: undefined }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('session.redact', (_, e) => {
    w.redactCalls += 1
    if (w.redactCalls === w.redactThrowAt) throw new Error('redact failed')
    if (w.redactThrowOn !== undefined && e.text.includes(w.redactThrowOn)) throw new Error('redact failed')
    return { value: w.redactWords.reduce((t, word) => t.split(word).join('[redacted]'), e.text) }
  })
  on('vcs.detect', () => ({ vcs: 'git', root: w.vcs.root, mainRoot: w.vcs.mainRoot, revision: null, branch: null, defaultBranch: null, remote: null }))
  on('fs.stat', (_, e) => {
    if (e.path === ROOT || e.path === MAIN) return { value: { kind: 'dir', size: 0, mtimeMs: 0, isLink: false } }
    const link = w.links.get(e.path)
    if (link !== undefined) return { value: { kind: 'file', size: 10, mtimeMs: 0, isLink: true, realPath: link } }
    const text = w.files.get(e.path)
    if (text !== undefined) return { value: { kind: 'file', size: text.length, mtimeMs: 0, isLink: false, realPath: e.path } }
    throw new Error(`stat failed: ENOENT ${e.path}`)
  })
  on('session.cwd', () => ({ value: w.cwd }))
  on('session.root', () => ({ value: w.root }))
  on('fs.read', (_, e) => {
    w.reads.push(e.path)
    if (e.path === w.readHang) return new Promise<never>(() => {})
    if (e.path === w.readFail) throw new Error('read failed: EACCES permission denied')
    const text = w.files.get(e.path)
    if (text === undefined) throw new Error(`read failed: ENOENT ${e.path}`)
    return { value: text }
  })
  on('fs.write', (_, e) => {
    w.files.set(e.path, e.text)
    return { value: undefined }
  })
  on('tool.register', (_, e) => {
    w.specs.push(e as never)
    return { value: { tool: `mcp__secret-steward__${e.name}` } }
  })
  on('command.register', (_, e) => {
    w.commands.push(e.name)
    return { value: { command: e.name } }
  })
  on('prompt.compose', () => ({ sections: [] }))
  on('prompt.submit', (_, e) => ({ text: e.text }))
  on('classic.PreToolUse', () => ({}))
  // The bottom of the chain stands for the engine. A `$.tool.call` reaches it as `tool.run`:
  // it answers the ask dialog and "runs" Bash, recording the command as our rewrite left it.
  // The engine checks a call after tool.call: whatever it is shown here is what the plugin left, whether or not the checks then let it run.
  on('tool.check', (_, e) => {
    const command = (e.input as { command?: unknown } | undefined)?.command
    if (typeof command === 'string') w.checked.push(command)
    if (typeof command === 'string' && command.startsWith(`'${HELPER}'`)) w.called.push(command)
    return { decision: (typeof command === 'string' ? w.engineOf?.(command) : undefined) ?? w.engineVerdict }
  })
  on('tool.judge', () => ({ decision: 'allow' }))
  on('ui.render', { component: 'AskUserQuestion' }, (_, e, next) => {
    w.drawnQuestions.push(String((e.props.questions[0] as { question?: unknown }).question))
    return next(e)
  })
  on('ui.render', { component: 'ToolGroup' }, (_, e, next) => {
    w.groupExpanded.push(e.props.isExpanded)
    return next(e)
  })
  on('ui.invalidate', (_, e, next) => {
    w.invalidations += 1
    if (w.invalidateFail) throw new Error('invalidate failed')
    return next(e)
  })
  on('turn.start', (_, e) => ({ turnId: e.turnId }))
  on('turn.abort', (_, e) => {
    w.aborts.push(e.turnId)
    if (w.abortFail) throw new Error('abort failed')
    return { value: undefined } as never
  })
  on('tool.run', async (_, e) => {
    const call = e as never as Record<string, unknown>
    if (call['tool'] === 'Monitor') {
      w.monitors.push(String(call['command']))
      return { ref: 1, result: { taskId: 't', timeoutMs: 1 } } as never
    }
    if (call['tool'] === 'AskUserQuestion') {
      const questions = call['questions'] as { question: string; options: { label: string }[] }[]
      const q = questions[0]!
      w.asks.push({ question: q.question, options: q.options.map(o => o.label) })
      w.onAsk?.()
      await (w.askGates?.shift() ?? w.askGate)
      const pick = w.askQueue.shift() ?? w.askAnswer
      if (pick === 'reject') return { deny: 'dismissed' }
      const answer = pick === 'approve' ? q.options[1]!.label : pick
      return { ref: 1, result: { questions, answers: { [q.question]: answer } } } as never
    }
    if (call['tool'] === 'Bash') {
      w.bash.push({ command: String(call['command']), run_in_background: call['run_in_background'] as boolean | undefined })
      if (w.bashDeny !== undefined) return { deny: w.bashDeny }
      if (w.bashError !== undefined) return { isError: true, result: w.bashError, text: w.bashError, ref: 1 } as never
      return { ref: 1, result: { ...w.bashOut, interrupted: false } } as never
    }
    return { deny: 'no engine tool' }
  })
  on('http.fetch', (_, e) => {
    const body = JSON.parse(String(e.init?.body)) as { model: string; state: { command: string }; questions: Record<string, unknown> }
    w.jevFetches.push(body.state.command)
    w.jevBodies.push(body)
    w.jevKeys.push(String((e.init?.headers as Record<string, string> | undefined)?.['authorization']).replace('Bearer ', ''))
    if (w.jevP === 'error') return { value: { status: 500, ok: false, headers: {}, text: 'boom' } }
    const out: Record<string, { noul: number }> = answers(w.jevP)
    if (w.jevForeign !== undefined) out['foreign_host'] = { noul: w.jevForeign }
    for (const k of Object.keys(body.questions)) if (k.startsWith('rule_')) out[k] = { noul: w.jevRule[k] ?? w.jevRuleDefault }
    return { value: { status: 200, ok: true, headers: {}, text: JSON.stringify({ answers: out }) } }
  })
  on('model.complete', (_, e) => {
    const usage = { input_tokens: 1, output_tokens: 1 }
    if (e.system === DIGEST_SYSTEM) {
      w.digestPrompts.push(e.prompt)
      w.digestMaxTokens.push((e as { maxTokens?: number }).maxTokens ?? 0)
      if (w.digestText === 'throw') throw new Error('model failed')
      if (w.digestText === 'hang') return new Promise<never>(() => {})
      if (w.digestText === 'error') return { value: { isAnswered: false, reason: 'timeout', usage } as never }
      return { value: { isAnswered: true, text: w.digestText, usage } as never }
    }
    if (e.system === RULES_SYSTEM) {
      w.ruleCalls += 1
      w.ruleMaxTokens.push((e as { maxTokens?: number }).maxTokens ?? 0)
      w.rulePrompts.push(e.prompt)
      w.ruleSystems.push(e.system as string)
      if (w.rulesAnswer === 'error') return { value: { isAnswered: false, reason: 'timeout', usage } as never }
      if (typeof w.rulesAnswer === 'string') return { value: { isAnswered: true, text: w.rulesAnswer, usage } as never }
      const verdicts = w.rulesAnswer
      const keys = [...e.prompt.matchAll(/^(rule_\d+) \(secret/gm)].map(m => m[1]!)
      return { value: { isAnswered: true, text: JSON.stringify({ rules: keys.map(id => ({ id, evidence: 'x', verdict: verdicts[id] ?? 'ok' })) }), usage } as never }
    }
    w.haikuCalls += 1
    w.haikuPrompts.push(e.prompt)
    if (w.haikuText === 'error') return { value: { isAnswered: false, reason: 'timeout', usage } as never }
    return { value: { isAnswered: true, text: w.haikuText, usage } as never }
  })
  on('process.run', async (_, e) => {
    const argv = e.argv
    w.runs.push({ argv, stdin: e.init?.stdin, timeoutMs: e.init?.timeoutMs })
    const ok = { value: { exitCode: 0, stdout: '', stderr: '', isStdoutTruncated: false, isStderrTruncated: false } }
    if (argv[0] === HELPER && argv[1] === 'call') return { value: await fakeHelper(w, String(e.init?.stdin ?? '')) }
    return ok
  })
  on('process.hookEnv', () => ({ value: { CLAUDE_PLUGIN_DATA: '/data/secret-steward', CLAUDE_PLUGIN_ROOT: '/plugin' } }))
  return w
}

export const secretsOf = (w: World) => w.helper.secrets
export const grantsOf = (w: World) => w.helper.grants
export const logOf = (w: World) => (w.store.get('log') ?? []) as LogEntry[]
// `$` comes in as unknown: comparing the engine interface with a narrow shape is too deep for tsc (TS2589).
export const bashCall = ($: unknown, command: string, extra: object = {}) =>
  ($ as { tool: { call: (e: never) => Promise<unknown> } }).tool.call({ tool: 'Bash', command, tool_use_id: 'u1', ...extra } as never) as Promise<{ deny?: string }>

/** The text of a wrapped command (docs/protocol.md, "Running a command"), written out here and not built by the code under test. */
export const wrapText = (ticket: string, names: string[], command: string, over: { root?: string; main?: string | null } = {}): string => {
  const main = over.main === undefined ? null : over.main
  const h = `'${HELPER}'`
  return `${h} run --ticket ${ticket} --names ${names.join(',')} --root ${over.root ?? ROOT}${main === null ? '' : ` --main ${main}`} -- '${command.split("'").join("'\\''")}'; ss=$?; cd -- "$(${h} cwd ${ticket})"; (exit $ss)`
}

export const ticketOf = (command: string): string => /--ticket ([0-9a-f]{32}) /.exec(command)![1]!
export const typingCalls = (w: World): number => w.helper.calls.filter(c => c['op'] === 'add' || c['op'] === 'set_value').length
export const callsOf = (w: World, op: string) => w.helper.calls.filter(c => c['op'] === op)
/** Runs a command through tool.call and returns the command the engine would run, as the plugin wrapped it. */
export async function wrapped($: unknown, w: World, command: string, extra: object = {}): Promise<string> {
  const before = w.called.length
  const r = await bashCall($, command, extra)
  expect(r.deny).toBeUndefined()
  expect(w.called.length).toBe(before + 1)
  return w.called.at(-1)!
}

// A real call carries a tool_use_id (a check without one is a query and leaves no trace), so each check here is its own call.
export let checkSeq = 0

export const check = ($: unknown, command: string) =>
  ($ as { tool: { check: (e: never) => Promise<unknown> } }).tool.check({ tool: 'Bash', input: { command }, tool_use_id: `check-${checkSeq++}` } as never) as Promise<{ decision: string; reason?: string }>

/** The own dialog waits up to 300 ms for the box of its row: lets that elapse for a call that was just started, unless the test is about that wait. */
function afterRowWait<T>(started: T): T {
  const clock = waitClock
  if (!rowWait.manual && clock !== undefined) waitOwed = clock.settle().then(() => clock.advance(300))
  return started
}

export const request = ($: unknown, input: object) =>
  afterRowWait(requestAlone($, input))

const requestAlone = ($: unknown, input: object) =>
  ($ as { tool: { run: (e: never) => Promise<unknown> } }).tool.run({ tool: REQUEST, tool_use_id: 'r1', ...input } as never) as Promise<{ deny?: string; result?: unknown; content?: { type: string; text: string }[] }>

export const slash = ($: unknown, args: string) =>
  ($ as { command: { run: (e: never) => Promise<unknown> } }).command.run({ command: 'secret', args, origin: { kind: 'composer' }, presentation: { isFullscreen: false, columns: 100 } } as never) as Promise<{ text?: string }>

export const textOf = (r: { content?: { text: string }[] }) => (r.content ?? []).map(c => c.text).join('\n')
export const callTool = ($: unknown, name: string, input: object = {}) =>
  (name === 'request_secret' ? afterRowWait : <T>(x: T) => x)(callAlone($, name, input))

const callAlone = ($: unknown, name: string, input: object) =>
  ($ as { tool: { run: (e: never) => Promise<unknown> } }).tool.run({ tool: tool(name), tool_use_id: 'r1', ...input } as never) as Promise<{
    deny?: string
    result?: unknown
    content?: { type: string; text: string }[]
  }>

export const slashFrom = ($: unknown, args: string, origin: object) =>
  ($ as { command: { run: (e: never) => Promise<unknown> } }).command.run({ command: 'secret', args, origin, presentation: { isFullscreen: false, columns: 100 } } as never) as Promise<{ text?: string }>

export const notes = (w: World): string[] => w.session.appended().map(r => JSON.stringify(r))
/** Everything the test world could have kept: no place may hold the fake value. */
export function expectNoValue(w: World, ...answers: unknown[]) {
  const places = JSON.stringify({
    answers,
    logs: w.logs,
    toasts: w.toasts,
    store: [...w.store.entries()],
    log: logOf(w),
    appended: w.session.appended(),
    bash: w.bash,
    helper: w.helper.calls.filter(c => c['op'] !== 'mask'),
    haiku: w.haikuPrompts,
    digest: w.digestPrompts,
    jev: w.jevFetches,
    jevBodies: w.jevBodies,
    rules: w.rulePrompts,
  })
  expect(places).not.toContain(FAKE)
  expect(places).not.toContain(FAKE_NEW)
  // The plugin starts no program but the helper.
  expect(w.runs.every(run => run.argv[0] === HELPER)).toBe(true)
}

/** The person types `value` into the helper's window while `pending` waits on it. */
export async function typeInto<T>(_$: unknown, w: World, pending: Promise<T>, value = FAKE): Promise<T> {
  w.helper.typed = value
  await w.clock.settle()
  return pending
}

export const DENIED = 'The person did not approve this; nothing changed. Do not retry unless they ask.'
export const HINT = 'Call list_secrets for the full list.'
export const usedRows = (w: World) => w.logs.filter(l => l.startsWith('used '))
export const digestRows = (w: World) => w.logs.filter(l => l.includes('Does:'))
export const LEAK_CMD = `echo "$${GH}" > a.txt`
export const TODAY = (why: string) => `secret-steward: this command may expose ${GH} (the value could be printed, saved or sent elsewhere). ${why}`
export const STRIPE = 'STRIPE_KEY_q1w2e3'
export const ruled = (name: string, rules: [Rule['kind'], string][], description = 'GitHub token for gh'): Secret => ({
  ...secret(name, description),
  rules: rules.map(([kind, text], i) => ({ id: i + 1, kind, text, by: 'agent' as const, at: 1 })),
})

export const PUSH = `git push origin main # $${GH}`
export const NO_MAIN = 'never push to the main branch'
export const refusedText = (name: string, id: number, text: string) =>
  `secret-steward: refused. This command breaks rule ${id} of ${name}: "${text}". Change the command so it follows the rule, then run it again. Do not work around it with a script or another tool.`

export const foreignTrace = JSON.stringify({ sinks: [{ secret: GH, path: 'normal', sink: 'foreign', form: 'whole' }], case_for_other_label: 'x', label: 'leak' })
/** A world whose GH secret holds the given rules, with Jev clear on the leak questions so only the rules decide. */
export function ruleWorld(on: On, rules: [Rule['kind'], string][], extra: Secret[] = [], brokenClock = false): World {
  const w = world(on, { secrets: [ruled(GH, rules), ...extra], brokenClock })
  w.jevP = 0.05
  return w
}

export const COMPOSE = { model: 'm', promptModel: 'm', surfaces: [], tools: [], outputStyle: null, traits: [] } as never
export const countOf = (text: string, part: string): number => text.split(part).length - 1
export const checkId = ($: unknown, command: string, id?: string) =>
  ($ as { tool: { check: (e: never) => Promise<unknown> } }).tool.check({ tool: 'Bash', input: { command }, ...(id === undefined ? {} : { tool_use_id: id }) } as never) as Promise<{ decision: string; reason?: string }>

export const REFUSE_SETUP = (w: World) => {
  w.jevRule = { rule_1: 0.95 }
  w.rulesAnswer = { rule_1: 'broken' }
}

export const prefixCount = (text: string) => text.split('secret-steward:').length - 1
export const MARK = 'FILE_MARKER_8c1f'
export const SQL = `${ROOT}/q.sql`
export const RUN = `psql -f q.sql # $${GH}`
export const promptsOf = (w: World) => w.rulePrompts
/** Everywhere a file's text must not reach: every place `expectNoValue` lists except the rules judge's own prompt. */
export function expectNoFileText(w: World, marker: string, ...answers: unknown[]) {
  const places = JSON.stringify({
    answers,
    logs: w.logs,
    toasts: w.toasts,
    store: [...w.store.entries()],
    log: logOf(w),
    appended: w.session.appended(),
    haiku: w.haikuPrompts,
    digest: w.digestPrompts,
    jev: w.jevFetches,
    jevBodies: w.jevBodies,
    asks: w.asks,
  })
  expect(places).not.toContain(marker)
}

export const OWN_CMD = `deploy --env prod # $${GH}`
export const NO_RUN = "Don't run it"
export const RUN_ONCE = 'Run it once'
export const OWN_RULES: [Rule['kind'], string][] = [['block', NO_MAIN], ['ask', 'staging only']]
/** A world where rule 2 (an ask rule) is judged broken by both judges, so a check of OWN_CMD stops for the person. */
export function ownWorld(on: On, rules: [Rule['kind'], string][] = OWN_RULES): World {
  const w = ruleWorld(on, rules)
  w.jevRule = { rule_2: 0.95 }
  w.rulesAnswer = { rule_2: 'broken' }
  return w
}

export type CheckOver = { approver?: 'person' | 'host'; agentId?: string; id?: string | null }
/** A real call where a person can be asked, unless `over` says otherwise. */
export const checkOwn = ($: unknown, command: string, over: CheckOver = {}) => {
  const { id, ...rest } = over
  const body = { tool: 'Bash', input: { command }, approver: 'person', ...(id === null ? {} : { tool_use_id: id ?? `own-${checkSeq++}` }), ...rest }
  const result = ($ as { tool: { check: (e: never) => Promise<unknown> } }).tool.check(body as never) as Promise<{ decision: string; reason?: string }>
  return afterRowWait(result)
}

export const startTurn = ($: unknown, turnId: string, agentId?: string) =>
  ($ as { turn: { start: (e: never) => Promise<unknown> } }).turn.start({ text: 'go', turnId, ...(agentId === undefined ? {} : { agentId }) } as never)

export const checkLog = (w: World) => logOf(w).filter(l => l.kind === 'check').map(l => l.outcome)
export const gate = (w: World): (() => void) => {
  let release!: () => void
  w.askGate = new Promise<void>(r => (release = r))
  return release
}

/** Draws the open dialog, as the engine does before the person can answer it. */
export async function drawOpen($: unknown, w: World, index = 0) {
  await w.clock.settle()
  const ui = await mountAsk($, 'terminal', w.asks[index]!.question, `ask-drawn-${index}`)
  await ui.unmount()
}

/** A check whose dialog is drawn first and then answered by the world's `askAnswer`. */
export async function checkDrawn($: unknown, w: World, over: CheckOver = {}, command = OWN_CMD) {
  const release = gate(w)
  const pending = checkOwn($, command, over)
  await drawOpen($, w)
  release()
  return pending
}

export const askProps = (question: string) => ({
  tool: 'AskUserQuestion',
  questions: [{ question, header: 'Secret', multiSelect: false, options: [{ label: NO_RUN, description: '' }, { label: RUN_ONCE, description: '' }] }],
})

export const mountAsk = ($: unknown, surface: 'terminal' | 'desktop' | 'mobile', question: string, requestId = 'ask-1') =>
  ($ as { ui: { mount: (e: never) => Promise<{ drawn: () => Promise<unknown>; findAll: (q: object) => Promise<{ text?: string }[]>; unmount: () => Promise<unknown> }> } }).ui.mount({
    plugin: 'secret-steward',
    surface,
    component: 'AskUserQuestion',
    requestId,
    props: askProps(question),
  } as never)

export async function wideRule($: unknown, on: On, text: string) {
  const w = ownWorld(on, [['block', NO_MAIN], ['ask', text]])
  w.digestText = `Does: ${'d'.repeat(140)}\nRisk: ${'r'.repeat(140)}`
  const release = gate(w)
  await ($ as { session: { start: (e: never) => Promise<unknown> } }).session.start(START as never)
  const pending = checkOwn($, OWN_CMD)
  await w.clock.settle()
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await mountAsk($, surface, w.asks[0]!.question, `wide-${surface}`)
    expect(JSON.stringify(await ui.drawn())).toContain('May break rule 2')
    await ui.unmount()
  }
  release()
  await pending
}

export type Surface = 'terminal' | 'desktop' | 'mobile'
export type MountedUi = { drawn: () => Promise<unknown>; findAll: (q: object) => Promise<{ text?: string }[]>; unmount: () => Promise<unknown> }
export type Mount = { ui: { mount: (e: never) => Promise<MountedUi> } }
export let rowSeq = 0
export const rowProps = (id: string, command = OWN_CMD) => ({ tool_use_id: id, tool: 'Bash', input: { command }, isRunning: true, isErrored: false, isInterrupted: false })
/** The transcript row of a Bash call, as the engine hands it to the render hooks. */
export const mountRow = ($: unknown, surface: Surface, id: string) =>
  ($ as Mount).ui.mount({ plugin: 'secret-steward', surface, component: 'ToolUse', requestId: id, props: rowProps(id) } as never)

/** The transcript row of a request_secret call. */
export const mountRequestRow = ($: unknown, surface: Surface, id: string, input: object) =>
  ($ as Mount).ui.mount({ plugin: 'secret-steward', surface, component: 'ToolUse', requestId: id, props: { ...rowProps(id), tool: REQUEST, input } } as never)

export const mountGroup = ($: unknown, surface: Surface, ids: string[]) =>
  ($ as Mount).ui.mount({
    plugin: 'secret-steward',
    surface,
    component: 'ToolGroup',
    requestId: `group-${rowSeq++}`,
    props: { calls: ids.map(id => rowProps(id)), isActive: true, isExpanded: false },
  } as never)

export const drawnText = async (ui: MountedUi) => JSON.stringify(await ui.drawn())
export const BOX_QUESTION_FULL = 'Run this command? It may break rule 1, and 2 more: see the red box above.'
export const hasBox = (all: string) => all.includes('May break')
export const RULE_TEXTS = [1, 2, 3].map(i => `rule ${i} ${'abc'[i - 1]!.repeat(230)}`.slice(0, 240))
/** Three ask rules broken, so the box holds three rules, Does and Risk. */
export function boxWorld(on: On, brokenClock = false): World {
  const w = ruleWorld(on, RULE_TEXTS.map(t => ['ask', t] as [Rule['kind'], string]), [], brokenClock)
  w.jevRule = { rule_1: 0.95, rule_2: 0.95, rule_3: 0.95 }
  w.rulesAnswer = { rule_1: 'broken', rule_2: 'broken', rule_3: 'broken' }
  return w
}

/** The row has the box while the dialog is open and is plain after it is answered. */
export async function rowIsPlainAfter($: unknown, on: On, answer: string, draw: boolean) {
  const w = boxWorld(on)
  w.askAnswer = answer
  await ($ as { session: { start: (e: never) => Promise<unknown> } }).session.start(START as never)
  const release = gate(w)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const open = await mountRow($, 'terminal', 'call-1')
  expect(hasBox(await drawnText(open))).toBe(true)
  await open.unmount()
  if (draw) await drawOpen($, w)
  release()
  await pending
  const after = await mountRow($, 'terminal', 'call-1')
  expect(hasBox(await drawnText(after))).toBe(false)
  await after.unmount()
  const group = await mountGroup($, 'terminal', ['call-1'])
  expect(w.groupExpanded.at(-1)).toBe(false)
  await group.unmount()
  return w
}

/** One outcome of the own dialog: the summary row is absent while it is open and present once after. */
export async function summaryAfter($: unknown, on: On, answer: string) {
  const w = boxWorld(on)
  w.askAnswer = answer
  await ($ as { session: { start: (e: never) => Promise<unknown> } }).session.start(START as never)
  const release = gate(w)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  expect(digestRows(w)).toEqual([])
  if (answer === 'reject') await drawOpen($, w)
  release()
  await pending
  expect(digestRows(w).length).toBe(1)
}

export const BRIEF_GH = `${GH}: GitHub token for gh. Its level: no prompt. Its rules: 1 (block) "${NO_MAIN}".`
/** One ask rule, judged with the given Jev probability and Haiku label. */
export function oneRule(on: On, jev: number, haiku: 'broken' | 'ok' | 'unsure') {
  const w = ruleWorld(on, [['ask', 'staging only']])
  w.jevRule = { rule_1: jev }
  w.rulesAnswer = { rule_1: haiku }
  return w
}

/** Opens the own dialog for OWN_CMD and returns what the row's box and the dialog's full question say. */
export async function openedText($: unknown, w: World, id = 'call-1') {
  const release = gate(w)
  const pending = checkOwn($, OWN_CMD, { id })
  await w.clock.settle()
  const row = await mountRow($, 'terminal', id)
  const box = await drawnText(row)
  await row.unmount()
  const ask = await mountAsk($, 'desktop', w.asks.at(-1)!.question, `a-${id}`)
  const card = await drawnText(ask)
  await ask.unmount()
  const question = w.asks.at(-1)!.question
  release()
  await pending
  return { box, card, question }
}

export const SETUP = '`secret-steward setup`'
export const DOWN_MODES = ['missing', 'unsigned-status', 'unsigned-error', 'protocol2', 'garbage', 'exit1'] as const
export const neverSecurity = (w: World) => expect(w.runs.every(r => r.argv[0] === HELPER && r.argv[1] === 'call')).toBe(true)
export const alwaysWorld = (on: On, extra: Partial<Secret> = {}): World => {
  const w = world(on, { secrets: [{ ...ruled(GH, OWN_RULES), level: 'always', ...extra }] })
  w.jevP = 0.05
  w.jevRule = { rule_2: 0.95 }
  w.rulesAnswer = { rule_2: 'broken' }
  return w
}

export const mountOutput = ($: unknown, text: string, surface: Surface = 'terminal', isErrored = false) =>
  ($ as Mount).ui.mount({ plugin: 'secret-steward', surface, component: 'CommandOutput', requestId: `out-${rowSeq++}`, props: { command: 'secret', args: 'list', text, isErrored } } as never)

export const TIP = '9.0.0 is ready. Run in a terminal: secret-steward setup'
export const tips = (w: World) => w.logs.filter(t => t === TIP).length
export const say = ($: unknown) => ($ as { prompt: { submit: (e: never) => Promise<unknown> } }).prompt.submit({ text: 'hello', origin: { kind: 'composer' } } as never)
