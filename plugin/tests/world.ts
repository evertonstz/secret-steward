// The engine and the helper, in memory, and the calls the tests make. One world per test.
import type { On } from 'claude-code'
import { expect, mock } from 'claude-code/testing'

import { type ErrorCode, HELPER, PROTOCOL, type Request } from '../hooks/lib/helper.js'
import type { Grant, Level, Rule, Secret } from '../hooks/lib/registry.js'

export const FAKE = 'fake-secret-value-123456'
export const GH = 'GH_TOKEN_x7k2p9'
export const AWS = 'AWS_KEY_a1b2c3'
export const ROOT = '/work/repo-wt'
export const MAIN = '/work/repo'
export const HINT = 'Call list_secrets for the full list.'
export const DOWN_MODES = ['missing', 'unsigned', 'garbage', 'exit1'] as const

type Op = Request['op']
type Req = Record<string, unknown> & { op: Op }

/** The signed helper, in memory: the protocol of docs/protocol.md, and a person who answers its window. */
export type FakeHelper = {
  secrets: Secret[]
  grants: Grant[]
  checkers: { jev: boolean; programs: { name: string; path: string; isTrusted: boolean }[] }
  mode: 'ok' | (typeof DOWN_MODES)[number]
  protocol: number
  update?: string
  /** Every request, in order. */
  calls: Req[]
  /** The requests that opened a window. */
  asked: Req[]
  /** The person's answer to the next window, then yes again. */
  answer: 'yes' | ErrorCode | { words: string }
  /** Why it cannot list, though it is signed and runs. */
  listFails?: string
  /** What the person picked in the next window. */
  picks: { level?: Level; rules?: number[]; kind?: 'path' | 'repo' }
  /** A paired tab has the page open. */
  pageWatched?: boolean
}

/** The link the fake helper gives to its page. */
export const PAGE_URL = 'http://localhost:8000/#t=made-up'

export type World = {
  helper: FakeHelper
  runs: { argv: readonly string[]; stdin?: string; timeoutMs?: number }[]
  /** Programs other than the helper that the plugin started: only the openers of the page. */
  opens: (readonly string[])[]
  /** Openers that fail, by their program. */
  openFails: string[]
  /** What the bottom of tool.run saw: the command after our rewrite. */
  bash: string[]
  monitors: string[]
  /** Every command the engine's own rules were asked about. */
  checked: string[]
  /** The engine's verdict for a command; `allow` when it says nothing. */
  engineOf?: (command: string) => 'allow' | 'ask' | 'deny'
  /** The engine refuses the wrapped command itself. */
  bashDeny?: string
  /** The folder of the session; `/cd` moves it. */
  root: string
  env: Record<string, string>
  appended: unknown[]
  appendFail: boolean
  /** Prompts the plugin submitted. */
  submitted: { text: string }[]
  submitFail?: boolean
  logs: string[]
  tools: string[]
  commands: string[]
  asks: number
  now: number
}

export const secret = (name: string, description: string, over: Partial<Secret> = {}): Secret => ({ name, description, home: ROOT, by: 'person', level: 'open', rules: [], programs: [], ...over })

const RANK: Record<Level, number> = { open: 0, session: 1, always: 2 }
const stdoutOf = (value: unknown) => ({ exitCode: 0, stdout: JSON.stringify(value), stderr: '', isStdoutTruncated: false, isStderrTruncated: false })

/** What the real one refuses before a window opens, in short: `check` in crates/steward-core/src/policy.rs. */
function refusedText(req: Req): string | undefined {
  const rules = (req['rules'] as { text: string }[] | undefined) ?? []
  const texts = [req['description'], req['text'], ...rules.map(r => r.text)].filter(t => t !== undefined).map(String)
  if (texts.some(t => t.trim() === '')) return 'The text is empty.'
  if (texts.some(t => /[A-Za-z0-9]{32}/.test(t))) return 'The text looks like it holds a secret value.'
  if (((req['programs'] as string[] | undefined) ?? []).some(p => p.includes(' '))) return 'A program is a bare name such as psql, or an absolute path.'
  return undefined
}

function answerOf(h: FakeHelper, req: Req): unknown {
  const no = (error: ErrorCode, message = `The helper says ${error}.`) => ({ ok: false, error, message })
  if (req.op === 'status') return { ok: true, version: '0.1.0', protocol: h.protocol, signed: h.mode !== 'unsigned', update: h.update }
  if (h.mode === 'unsigned') return no('unsigned')
  if (req.op === 'list' && h.listFails !== undefined) return no('internal', h.listFails)
  if (req.op === 'list') return { ok: true, protocol: h.protocol, secrets: h.secrets, grants: h.grants, update: h.update }
  if (req.op === 'window') return { ok: true }
  if (req.op === 'page' && h.pageWatched === true && req['new'] !== true) return { ok: true, watched: true, place: 'mac' }
  if (req.op === 'page') return { ok: true, url: PAGE_URL, place: 'mac' }
  if (req.op === 'checkers') return { ok: true, checkers: h.checkers }
  const name = String(req['name'] ?? '')
  const s = h.secrets.find(x => x.name === name)
  const isAgent = req['by'] === 'agent'
  const isAboutSecret = !['add', 'run_once', 'jev_key', 'checker_add', 'checker_trust', 'checker_remove'].includes(req.op)
  if (isAboutSecret && s === undefined) return no('unknown_secret')
  // What Claude may not ask for is refused before any window, as the real one does.
  if (isAgent && s !== undefined) {
    const level = req['level'] as Level | undefined
    const programs = req['programs'] as string[] | undefined
    const widens = programs !== undefined && s.programs.length > 0 && (programs.length === 0 || programs.some(p => !s.programs.includes(p)))
    const softens = req.op === 'rule_kind' && req['kind'] === 'ask'
    if (widens || softens || req.op === 'rule_remove' || (level !== undefined && RANK[level] < RANK[s.level])) return no('not_allowed')
  }
  const wrong = refusedText(req)
  if (wrong !== undefined) return no('invalid', wrong)
  h.asked.push(req)
  const { answer, picks } = h
  h.answer = 'yes'
  h.picks = {}
  if (typeof answer === 'object') return no('declined', `The person said no. They wrote: "${answer.words}"`)
  if (answer === 'declined') return no('declined', 'The person said no.')
  if (answer === 'timeout') return no('timeout', 'Nobody answered within a minute.')
  if (answer !== 'yes') return no(answer)
  const by = isAgent ? 'agent' : 'person'
  const set = (next: Secret) => {
    h.secrets = h.secrets.map(x => (x.name === next.name ? next : x))
    return { ok: true, secret: next }
  }
  const ws = req['workspace'] as { root: string; mainRoot: string | null }
  switch (req.op) {
    case 'add': {
      const rules = (req['rules'] as { kind: Rule['kind']; text: string }[]).map((r, i) => ({ id: i + 1, kind: r.kind, text: r.text }))
      const added = secret(`${String(req['base']).toUpperCase()}_n3w0n3`, String(req['description']), {
        home: String(req['home']), by, programs: req['programs'] as string[],
        level: picks.level ?? (req['level'] as Level | undefined) ?? 'session', rules: rules.filter(r => picks.rules === undefined || picks.rules.includes(r.id)),
      })
      h.secrets = [...h.secrets, added]
      return { ok: true, secret: added }
    }
    case 'edit': {
      const { description, level, programs } = req as { description?: string; level?: Level; programs?: string[] }
      return set({ ...s!, ...(description === undefined ? {} : { description }), ...(level === undefined ? {} : { level }), ...(programs === undefined ? {} : { programs }) })
    }
    case 'rule_add': {
      const id = s!.rules.reduce((m, r) => Math.max(m, r.id), 0) + 1
      return { ...set({ ...s!, rules: [...s!.rules, { id, kind: req['kind'] as Rule['kind'], text: String(req['text']) }] }), id }
    }
    case 'rule_kind':
      return set({ ...s!, rules: s!.rules.map(r => (r.id === req['id'] ? { ...r, kind: req['kind'] as Rule['kind'] } : r)) })
    case 'rule_remove':
      return set({ ...s!, rules: s!.rules.filter(r => r.id !== req['id']) })
    case 'allow': {
      const kind = (req['only'] as 'path' | 'repo' | undefined) ?? picks.kind ?? 'path'
      h.grants = [...h.grants, { name, key: kind === 'repo' ? ws.mainRoot! : ws.root, kind }]
      return { ok: true, secret: s, kind }
    }
    case 'stop_allowing':
      h.grants = h.grants.filter(g => !(g.name === name && (g.key === ws.root || g.key === ws.mainRoot)))
      return { ok: true, stopped: true }
    case 'remove':
      h.secrets = h.secrets.filter(x => x.name !== name)
      h.grants = h.grants.filter(g => g.name !== name)
      return { ok: true }
    case 'jev_key':
      h.checkers = { ...h.checkers, jev: true }
      return { ok: true, checkers: h.checkers }
    case 'checker_add':
      h.checkers = { ...h.checkers, programs: [...h.checkers.programs, { name, path: String(req['path']), isTrusted: false }] }
      return { ok: true, checkers: h.checkers }
    case 'checker_trust':
      h.checkers = { ...h.checkers, programs: h.checkers.programs.map(p => (p.name === name ? { ...p, isTrusted: true } : p)) }
      return { ok: true, checkers: h.checkers }
    case 'checker_remove':
      h.checkers = { ...h.checkers, programs: h.checkers.programs.filter(p => p.name !== name) }
      return { ok: true, checkers: h.checkers }
    case 'run_once':
      return { ok: true }
  }
}

export function world(on: On, seed: { secrets?: Secret[]; grants?: Grant[]; env?: Record<string, string> } = {}): World {
  const w: World = {
    helper: {
      secrets: seed.secrets ?? [secret(GH, 'GitHub token for gh'), secret(AWS, 'AWS key', { home: '/elsewhere' })],
      grants: seed.grants ?? [],
      checkers: { jev: false, programs: [] },
      mode: 'ok',
      protocol: PROTOCOL,
      calls: [],
      asked: [],
      answer: 'yes',
      picks: {},
    },
    runs: [],
    opens: [],
    openFails: [],
    bash: [],
    monitors: [],
    checked: [],
    root: ROOT,
    env: seed.env ?? {},
    appended: [], submitted: [],
    appendFail: false,
    logs: [],
    tools: [],
    commands: [],
    asks: 0,
    now: 0,
  }
  on('clock.now', () => ({ value: w.now }))
  // A timer fires at once: its wait is not what a test looks at.
  on('clock.after', () => ({ value: undefined }))
  mock.env(on, w.env)
  on('session.append', (_, e, next) => {
    // A refused append resolves to { deny }, it does not throw.
    if (w.appendFail) return { deny: 'append failed' } as never
    w.appended.push(e)
    return next(e)
  })
  on('ui.log', (_, e) => {
    w.logs.push(e.text)
    return { value: undefined }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('session.root', () => ({ value: w.root }))
  on('vcs.detect', () => ({ vcs: 'git', root: w.root, mainRoot: MAIN, revision: null, branch: null, defaultBranch: null, remote: null }))
  on('tool.register', (_, e) => {
    w.tools.push(e.name)
    return { value: { tool: `mcp__secret-steward__${e.name}` } }
  })
  on('command.register', (_, e) => {
    w.commands.push(e.name)
    return { value: { command: e.name } }
  })
  on('prompt.compose', () => ({ sections: [] }))
  on('prompt.submit', (_, e) => {
    if (e.origin?.kind === 'plugin') {
      if (w.submitFail) return { drop: 'no turn' }
      w.submitted.push({ text: e.text })
    }
    return { text: e.text }
  })
  // The bottom of the chain stands for the engine and its own permission rules.
  on('tool.check', (_, e) => {
    const command = String((e.input as { command?: unknown } | undefined)?.command)
    w.checked.push(command)
    return { decision: w.engineOf?.(command) ?? 'allow' }
  })
  on('tool.judge', () => ({ decision: 'allow' }))
  on('tool.run', (_, e) => {
    const call = e as never as Record<string, unknown>
    if (call['tool'] === 'Monitor') {
      w.monitors.push(String(call['command']))
      return { ref: 1, result: { taskId: 't', timeoutMs: 1 } } as never
    }
    if (call['tool'] === 'AskUserQuestion') w.asks += 1
    if (call['tool'] !== 'Bash') return { deny: 'no engine tool' }
    w.bash.push(String(call['command']))
    if (w.bashDeny !== undefined) return { deny: w.bashDeny }
    return { ref: 1, result: { stdout: 'ok', stderr: '', interrupted: false } } as never
  })
  on('process.run', (_, e) => {
    if (e.argv[0] !== HELPER) {
      w.opens.push(e.argv)
      return { value: { ...stdoutOf(null), stdout: '', exitCode: w.openFails.includes(String(e.argv[0])) ? 1 : 0 } }
    }
    w.runs.push({ argv: e.argv, stdin: e.init?.stdin, timeoutMs: e.init?.timeoutMs })
    const { helper: h } = w
    const req = JSON.parse(String(e.init?.stdin)) as Req
    h.calls.push(req)
    if (h.mode === 'missing') throw new Error('spawn failed: ENOENT')
    if (h.mode === 'garbage') return { value: { ...stdoutOf(null), stdout: 'not json at all' } }
    if (h.mode === 'exit1') return { value: { ...stdoutOf(null), exitCode: 1, stdout: '', stderr: 'boom' } }
    return { value: stdoutOf(answerOf(h, req)) }
  })
  return w
}

type Engine = {
  session: { start: (e: never) => Promise<unknown> }
  tool: { call: (e: never) => Promise<{ deny?: string; content?: { text: string }[] }>; check: (e: never) => Promise<{ decision: string; reason?: string }>; judge: (e: never) => Promise<{ decision: string }> }
  command: { run: (e: never) => Promise<{ text: string }> }
  prompt: { submit: (e: never) => Promise<unknown>; compose: (e: never) => Promise<{ sections: { text: string }[] }> }
}
const engine = ($: unknown) => $ as Engine
let seq = 0

export const start = ($: unknown, isInteractive = true) => engine($).session.start({ cwd: ROOT, surface: null, isInteractive } as never)
export const bash = ($: unknown, command: string) => engine($).tool.call({ tool: 'Bash', command, tool_use_id: `b${(seq += 1)}` } as never)
export const monitor = ($: unknown, command: string) => engine($).tool.call({ tool: 'Monitor', command, description: 'd', tool_use_id: `m${(seq += 1)}` } as never)
export const check = ($: unknown, command: string, tool = 'Bash') => engine($).tool.check({ tool, input: { command }, tool_use_id: `c${(seq += 1)}` } as never)
export const judge = ($: unknown, command: string) => engine($).tool.judge({ tool: 'Bash', input: { command } } as never)
export const compose = async ($: unknown): Promise<string> => (await engine($).prompt.compose({ model: 'm', promptModel: 'm', surfaces: [], tools: [], outputStyle: null, traits: [] } as never)).sections.map(s => s.text).join('\n')
export const say = ($: unknown) => engine($).prompt.submit({ text: 'hello', origin: { kind: 'composer' } } as never)
export const slash = async ($: unknown, args: string, kind = 'composer'): Promise<string> => (await engine($).command.run({ command: 'secret', args, origin: { kind } } as never)).text
export async function tool($: unknown, name: string, input: object = {}): Promise<string> {
  const r = await engine($).tool.call({ tool: `mcp__secret-steward__${name}`, ...input, tool_use_id: `t${(seq += 1)}` } as never)
  return (r.content ?? []).map(c => c.text).join('\n')
}
export const notes = (w: World): string => w.appended.map(r => JSON.stringify(r)).join('\n')
export const ops = (w: World): string[] => w.helper.calls.map(c => c.op).filter(op => op !== 'status' && op !== 'list')

/** What has to hold after every test, whatever it did: the plugin asks nothing itself, and starts nothing but the installed helper. */
export function expectThin(w: World): void {
  expect(w.asks).toBe(0)
  expect(w.opens.every(a => a.length === (a[0] === 'rex' ? 3 : 2) && (a[0] === 'rex' ? a[1] === 'open' : a[0] === '/usr/bin/open') && a.at(-1) === PAGE_URL)).toBe(true)
  expect(w.runs.every(r => r.argv[0] === HELPER && r.argv[1] === 'call' && r.argv.length === 2)).toBe(true)
}
