// The contract with the signed helper program (docs/protocol.md): the requests the plugin sends, how it reads the answers,
// and the command text that runs a Bash command through the helper. Pure: no `$`.

import { type Grant, isLevel, type Level, type Rule, type Secret, type Who, type Workspace } from './registry.js'

/** The only place the plugin looks for the helper. No option, variable or PATH lookup changes it: that would be a way to swap the program. */
export const HELPER = '/Library/Application Support/secret-steward/bin/secret-steward'
export const PROTOCOL = 2

export type ErrorCode = 'declined' | 'timeout' | 'unavailable' | 'unsigned' | 'unknown_secret' | 'not_usable' | 'not_allowed' | 'program_refused' | 'refused' | 'invalid' | 'internal'
const CODES: readonly string[] = ['declined', 'timeout', 'unavailable', 'unsigned', 'unknown_secret', 'not_usable', 'not_allowed', 'program_refused', 'refused', 'invalid', 'internal']

export type Request =
  | { op: 'status' }
  | { op: 'list' }
  /** Opens the window with the secrets. It answers at once. */
  | { op: 'window' }
  | { op: 'add'; base: string; description: string; home: string; by: Who; level?: Level; programs: string[]; rules: { kind: Rule['kind']; text: string }[] }
  | { op: 'edit'; name: string; by: Who; description?: string; level?: Level; programs?: string[]; newValue?: boolean }
  | { op: 'rule_add'; name: string; by: Who; kind: Rule['kind']; text: string }
  | { op: 'rule_kind'; name: string; by: Who; id: number; kind: Rule['kind'] }
  | { op: 'rule_remove'; name: string; by: Who; id: number }
  | { op: 'allow'; name: string; by: Who; workspace: Workspace; only?: Grant['kind'] }
  | { op: 'stop_allowing'; name: string; by: Who; workspace: Workspace }
  | { op: 'remove'; name: string; by: Who }
  | { op: 'run_once' }
  | { op: 'checkers' }
  | { op: 'jev_key' }
  | { op: 'checker_add'; name: string; path: string }
  | { op: 'checker_trust'; name: string }
  | { op: 'checker_remove'; name: string }
  /** Opens the localhost page and answers with a new link to it. */
  | { op: 'page'; new?: boolean }
  | { op: 'place'; place: 'mac' | 'page' }
  | { op: 'page_passkeys_remove' }

/** An answer: the fields of an `ok` one, or the error. `message` is one plain sentence for the person and the model. `dead`: the plugin got no answer at all (the program is missing, silent or printed no JSON). */
export type Answer = ({ ok: true } & Record<string, unknown>) | { ok: false; error: ErrorCode; message: string; dead?: true }

const asRecord = (v: unknown): Record<string, unknown> => (typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : {})

const NO_ANSWER: Answer = { ok: false, error: 'unavailable', message: 'The helper gave no usable answer.', dead: true }

/** The one JSON object a `call` printed, read tolerantly: text around it is ignored, an unknown error code is `internal`. Anything unreadable is `unavailable`. */
export function parseAnswer(text: string): Answer {
  const start = text.indexOf('{')
  const end = text.lastIndexOf('}')
  if (start < 0 || end < start) return NO_ANSWER
  let raw: Record<string, unknown>
  try {
    raw = asRecord(JSON.parse(text.slice(start, end + 1)))
  } catch {
    return NO_ANSWER
  }
  if (raw['ok'] === true) return { ...raw, ok: true }
  if (raw['ok'] !== false) return NO_ANSWER
  const code = typeof raw['error'] === 'string' && CODES.includes(raw['error']) ? (raw['error'] as ErrorCode) : 'internal'
  const message = typeof raw['message'] === 'string' && raw['message'].trim() !== '' ? raw['message'].trim().slice(0, 300) : 'The helper refused.'
  return { ok: false, error: code, message }
}

const str = (v: unknown): string => (typeof v === 'string' ? v : '')

function ruleOf(raw: unknown, i: number): Rule | undefined {
  const r = asRecord(raw)
  if (typeof r['text'] !== 'string') return undefined
  const id = typeof r['id'] === 'number' && Number.isInteger(r['id']) && r['id'] > 0 ? r['id'] : i + 1
  // An unknown kind counts as `block`, the stricter one.
  return { id, kind: r['kind'] === 'ask' ? 'ask' : 'block', text: r['text'] }
}

/** One secret of a helper answer, read tolerantly. An unknown level counts as `always`, the strictest. Undefined without a name. */
export function secretOf(raw: unknown): Secret | undefined {
  const s = asRecord(raw)
  const name = str(s['name'])
  if (name === '') return undefined
  return {
    name,
    description: str(s['description']),
    home: str(s['home']),
    by: s['by'] === 'agent' ? 'agent' : 'person',
    level: isLevel(s['level']) ? s['level'] : 'always',
    rules: (Array.isArray(s['rules']) ? s['rules'] : []).flatMap((r, i) => ruleOf(r, i) ?? []),
    programs: (Array.isArray(s['programs']) ? s['programs'] : []).filter((p): p is string => typeof p === 'string'),
  }
}

export type Listing = { secrets: Secret[]; grants: Grant[] }

/** The secrets and grants of a `list` answer; an entry that cannot be read is left out. */
export function listingOf(answer: Record<string, unknown>): Listing {
  const secrets = (Array.isArray(answer['secrets']) ? answer['secrets'] : []).flatMap(s => secretOf(s) ?? [])
  const grants = (Array.isArray(answer['grants']) ? answer['grants'] : []).flatMap((raw): Grant[] => {
    const g = asRecord(raw)
    if (typeof g['name'] !== 'string' || typeof g['key'] !== 'string') return []
    return [{ name: g['name'], key: g['key'], kind: g['kind'] === 'repo' ? 'repo' : 'path' }]
  })
  return { secrets, grants }
}

export type Checkers = { jev: boolean; programs: { name: string; path: string; isTrusted: boolean }[] }

/** The checkers of an answer, read tolerantly. */
export function checkersOf(answer: Record<string, unknown>): Checkers {
  const c = asRecord(answer['checkers'])
  const programs = (Array.isArray(c['programs']) ? c['programs'] : []).map(asRecord)
  return { jev: c['jev'] === true, programs: programs.map(p => ({ name: str(p['name']), path: str(p['path']), isTrusted: p['isTrusted'] === true })) }
}

/** Which side is too old to talk to the other, by the protocol number of a `status` or `list` answer. `list` says it since 0.3.0; without it the number is 1. */
export function tooOld(answer: Record<string, unknown>): 'plugin' | 'helper' | undefined {
  const protocol = answer['protocol'] ?? 1
  if (protocol === PROTOCOL) return undefined
  return typeof protocol === 'number' && protocol > PROTOCOL ? 'plugin' : 'helper'
}

/** The downloaded version that waits for `secret-steward setup`. Only a version number counts: it is shown to the person. */
export const updateOf = (answer: Record<string, unknown>): string | undefined =>
  typeof answer['update'] === 'string' && /^\d{1,9}\.\d{1,9}\.\d{1,9}$/.test(answer['update']) ? answer['update'] : undefined

// ---- running a command ----

/** `'text'` for a POSIX shell: a quote inside becomes `'\''`. */
export const shellQuote = (text: string): string => `'${text.split("'").join("'\\''")}'`

const SAFE_WORD = /^[A-Za-z0-9_/.,:=@%+-]+$/
const word = (text: string): string => (SAFE_WORD.test(text) ? text : shellQuote(text))

export type Run = { ticket: string; names: readonly string[]; root: string; command: string }

const after = (ticket: string): string => `; ss=$?; cd -- "$(${shellQuote(HELPER)} cwd ${ticket})"; (exit $ss)`

/**
 * The Bash command that runs the model's command through the helper (docs/protocol.md, "Running a command"): the command stays whole
 * and readable inside its quotes. No `--main`: the helper finds the main worktree itself.
 */
export const wrapCommand = (r: Run): string =>
  `${shellQuote(HELPER)} run --ticket ${r.ticket} --names ${r.names.join(',')} --root ${word(r.root)} -- ${shellQuote(r.command)}${after(r.ticket)}`

const unquote = (text: string): string => (text.startsWith("'") ? text.slice(1, -1).split("'\\''").join("'") : text)
const WORD = "(?:[A-Za-z0-9_/.,:=@%+-]+|'(?:[^']|'\\\\'')*')"
const escaped = (text: string): string => text.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&')
const HEAD = new RegExp(`^${escaped(shellQuote(HELPER))} run --ticket ([0-9a-f]{32}) --names ([A-Za-z0-9_,]*) --root (${WORD}) -- '`)

/** The parts of a command that is exactly the wrapper `wrapCommand` makes, or undefined. Nothing may stand before, inside or after it that the wrapper would not make. */
export function unwrapCommand(command: string): Run | undefined {
  const m = HEAD.exec(command)
  if (m === null) return undefined
  const ticket = m[1] as string
  const tail = `'${after(ticket)}`
  if (!command.endsWith(tail) || command.length < m[0].length + tail.length - 1) return undefined
  const body = command.slice(m[0].length, command.length - tail.length)
  const pieces = body.split("'\\''")
  // A quote that is not part of `'\''` would end the quoting early: this is not our wrapper.
  if (pieces.some(p => p.includes("'"))) return undefined
  const names = (m[2] as string) === '' ? [] : (m[2] as string).split(',')
  return { ticket, names, root: unquote(m[3] as string), command: pieces.join("'") }
}

// ---- what a command may not do with the helper ----

// The verbs that act through the helper. `--version` and `status` are the person's to read, so they are not here.
const HELPER_VERBS = /secret-steward['"]?[ \t]+['"]?(?:call|run|cwd|agent|setup|log|checker)\b/
const HELPER_PATH = /Application(?:\\ |[ +]|%20|['"]\s*['"]?)Support\/secret-steward\b/i

/** True when a command names the helper's verbs or its path: only the plugin may run the helper. */
export const mentionsHelper = (command: string): boolean => HELPER_VERBS.test(command) || HELPER_PATH.test(command)

/** Matches a command that reads the secret store by hand (D1): `security` with a read of an item, a dump or an export, or with the name of the helper's item. */
export const KEYCHAIN_READ = /\bsecurity\b[^;&|\n]*\b(find-generic-password|find-internet-password|dump-keychain|export)\b|\bsecurity\b[^\n]*\bsecret-steward\b/

/** True when `name` is used as `$NAME` or `${NAME}`. */
export const usedAsVariable = (command: string, name: string): boolean => new RegExp(`\\$\\{?${name}(?![A-Za-z0-9_])`).test(command)
