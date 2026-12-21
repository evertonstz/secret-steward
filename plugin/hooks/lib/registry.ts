/** Who acted: Claude asked for it (`agent`) or the person did. */
export type Who = 'agent' | 'person'
/** How a secret is guarded (D35): no prompt, one touch per session, a touch for every command. Ordered from the loosest. */
export type Level = 'open' | 'session' | 'always'
/** How a secret may be used (D27): `block` refuses a command that breaks it, `ask` puts it to the person. */
export type Rule = { id: number; kind: 'block' | 'ask'; text: string }
/** What the plugin uses of a secret as the helper lists it (docs/protocol.md). It never holds a value. */
export type Secret = {
  name: string
  description: string
  home: string
  by: Who
  level: Level
  rules: Rule[]
  /** Programs the secret may be used with; empty means any. */
  programs: string[]
}

export type Grant = { name: string; key: string; kind: 'path' | 'repo' }
export type Workspace = { root: string; mainRoot: string | null }

export const LEVELS: readonly Level[] = ['open', 'session', 'always']
const RANK: Record<Level, number> = { open: 0, session: 1, always: 2 }
export const isLevel = (v: unknown): v is Level => v === 'open' || v === 'session' || v === 'always'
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
const NOT_A_LIST = { error: 'programs must be a list of program names or absolute paths.' }

/** A program list as the model gave it, without duplicates. What a program may look like is the helper's to say, before any window. */
export function programsOf(input: unknown): { programs: string[] } | { error: string } {
  if (input === undefined) return { programs: [] }
  if (!Array.isArray(input) || !input.every((p): p is string => typeof p === 'string')) return NOT_A_LIST
  return { programs: [...new Set(input.map(p => p.trim()))] }
}

/** True when `to` allows a program that `from` does not: any program after a list, or a program outside the list. */
export function widensPrograms(from: readonly string[], to: readonly string[]): boolean {
  if (from.length === 0) return false
  return to.length === 0 || to.some(p => !from.includes(p))
}
