import { hides } from './visible.js'

/** Who acted: Claude asked for it (`agent`) or the person did. */
export type Who = 'agent' | 'person'
/** How a secret is guarded (D35): no prompt, one touch per session, a touch for every command. Ordered from the loosest. */
export type Level = 'open' | 'session' | 'always'
/** How a secret may be used (D27): `block` refuses a command that breaks it, `ask` puts it to the person. */
export type Rule = { id: number; kind: 'block' | 'ask'; text: string; by: Who; at: number }
/** A secret as the helper lists it (docs/protocol.md). The plugin never holds a value. */
export type Secret = {
  name: string
  base: string
  description: string
  home: string
  createdAt: number
  by: Who
  /** Whose words the description is: the last to write it. */
  describedBy: Who
  level: Level
  rules: Rule[]
  /** Programs the secret may be used with; empty means any. */
  programs: string[]
  locks: string[]
}

export type Grant = { name: string; key: string; kind: 'path' | 'repo'; at: number }
export type Workspace = { root: string; mainRoot: string | null }

export const LEVELS: readonly Level[] = ['open', 'session', 'always']
const RANK: Record<Level, number> = { open: 0, session: 1, always: 2 }
export const isLevel = (v: unknown): v is Level => v === 'open' || v === 'session' || v === 'always'
/** The stricter of two levels. */
export const stricter = (a: Level, b: Level): Level => (RANK[a] >= RANK[b] ? a : b)
/** True when `to` asks for less than `from`. */
export const isWeaker = (from: Level, to: Level): boolean => RANK[to] < RANK[from]

const trimSlash = (path: string): string => (path.length > 1 ? path.replace(/\/+$/, '') : path)

/** True when `path` is `key` or inside it; `/a/foo` does not cover `/a/foobar`. */
export function pathCovers(key: string, path: string): boolean {
  const k = trimSlash(key)
  const p = trimSlash(path)
  return p === k || p.startsWith(k === '/' ? '/' : `${k}/`)
}

/** True when the grant reaches the workspace: its folder covers it, or it is the repo's main root. */
export function grantReaches(g: Grant, ws: Workspace): boolean {
  if (g.kind === 'path') return pathCovers(g.key, ws.root)
  return ws.mainRoot !== null && g.key === ws.mainRoot
}

/** A secret is usable in the folder it was added in, and where a grant of its own reaches (D6). */
export function isUsable(secret: Secret, grants: readonly Grant[], ws: Workspace): boolean {
  if (pathCovers(secret.home, ws.root)) return true
  return grants.some(g => g.name === secret.name && grantReaches(g, ws))
}

export const usable = (secrets: readonly Secret[], grants: readonly Grant[], ws: Workspace): Secret[] =>
  secrets.filter(s => isUsable(s, grants, ws))

export const PROGRAMS_MAX = 8
/** The helper's own limit (`policy.rs`), in characters. */
const PROGRAM_LENGTH_MAX = 1024
const BARE_PROGRAM = /^[A-Za-z0-9][A-Za-z0-9._+-]*$/
const ABSOLUTE_PROGRAM = /^\/[^\s\p{Cc}\p{Cf}]*[^\s\p{Cc}\p{Cf}/]$/u

/** A program list: at most 8, each a bare program name or an absolute path with no white space; duplicates go. An empty list means any program. */
export function checkPrograms(input: unknown): { programs: string[] } | { error: string } {
  if (input === undefined) return { programs: [] }
  if (!Array.isArray(input)) return { error: 'programs must be a list of program names or absolute paths.' }
  const out: string[] = []
  for (const item of input) {
    if (typeof item !== 'string') return { error: 'programs must be a list of program names or absolute paths.' }
    const p = item.trim()
    if ([...p].length > PROGRAM_LENGTH_MAX || hides(p) || !(BARE_PROGRAM.test(p) || (ABSOLUTE_PROGRAM.test(p) && !p.split('/').includes('..')))) {
      return { error: `"${item.slice(0, 40)}" is not a program: use a bare name such as psql or an absolute path such as /opt/homebrew/bin/psql, with no spaces.` }
    }
    if (!out.includes(p)) out.push(p)
  }
  if (out.length > PROGRAMS_MAX) return { error: `programs has ${out.length} entries; the limit is ${PROGRAMS_MAX}.` }
  return { programs: out }
}

/** True when `to` allows a program that `from` does not: any program after a list, or a program outside the list. */
export function widensPrograms(from: readonly string[], to: readonly string[]): boolean {
  if (from.length === 0) return false
  return to.length === 0 || to.some(p => !from.includes(p))
}
