// Wraps a Bash command that names a secret, and remembers what it wrapped (D56).
import type { ToolCallResult } from 'claude-code'
import { unwrapCommand, wrapCommand } from './lib/helper.js'
import { findNames } from './lib/names.js'
import type { Level } from './lib/registry.js'
import { helperRefusal, monitorRefusal, usedLine } from './lib/text.js'
import type { $ } from './engine.js'
import { ensureGrants } from './secrets.js'
import { currentWorkspace, listing, randomTicket, surelySecret } from './steward.js'
import { staleNotes } from './told.js'

const USED_ROW_EVERY_MS = 10_000
/** What the plugin remembers of one command it wrapped: its ticket is how the helper and the later hooks find it again. */
export type Ticketed = { ticket: string; command: string; wrapped: string; names: string[]; levels: Record<string, Level> }
const TICKETS_MAX = 500

// Invariant: one entry per injected secret name, the ms its used row last printed, pruned once older than
// USED_ROW_EVERY_MS and reset on reload. Module memory only (never the store). Each name has its own window.
let usedAt = new Map<string, number>()
// Ticket -> the command it was made for (bounded). A command is wrapped only by this plugin, so a ticket not here is not ours.
export let tickets = new Map<string, Ticketed>()
type BashCall = { command: string } & Record<string, unknown>

/** The tool.call body, typed loosely: the engine's Bash call type is too deep for tsc to narrow here (TS2589). */
export async function injectBash($: $, e: BashCall, next: (e: BashCall) => Promise<ToolCallResult>): Promise<ToolCallResult> {
  const l = await listing($)
  if (!l.ok) {
    // Which names are secrets is unknown now: refuse only what surely is one.
    const sure = findNames(e.command).filter(n => surelySecret(e.command, n))
    return sure.length === 0 ? next(e) : { deny: helperRefusal(sure, l.text) }
  }
  const named = findNames(e.command).flatMap(n => l.secrets.filter(s => s.name === n))
  if (named.length === 0) return next(e)
  const refused = await ensureGrants($, named, l.grants)
  if (refused !== undefined) return { deny: refused }
  await staleNotes($, named, true)
  const ws = await currentWorkspace($)
  const names = named.map(s => s.name)
  const ticket = randomTicket()
  // No --main: the helper finds the main worktree itself, and a wrong one is refused.
  const wrapped = wrapCommand({ ticket, names, root: ws.root, main: null, command: e.command })
  if (tickets.size >= TICKETS_MAX) tickets.delete(tickets.keys().next().value as string)
  tickets.set(ticket, { ticket, command: e.command, wrapped, names, levels: Object.fromEntries(named.map(s => [s.name, s.level])) })
  // `run_in_background` stays as the model set it: the helper masks the stream itself.
  return next({ ...e, command: wrapped })
}

/** Monitor runs a shell command outside the helper: one that names a secret is refused, and Bash is named instead. */
export async function refuseMonitor($: $, command: string): Promise<{ deny: string } | undefined> {
  const l = await listing($)
  const names = findNames(command).filter(n => (l.ok ? l.secrets.some(s => s.name === n) : surelySecret(command, n)))
  return names.length === 0 ? undefined : { deny: monitorRefusal(names) }
}

/** The names a wrapped command runs with, from the ticket the plugin made; none for any other command. */
function wrappedNames(command: string): string[] {
  const run = unwrapCommand(command)
  const made = run === undefined ? undefined : tickets.get(run.ticket)
  return made !== undefined && made.wrapped === command ? made.names : []
}

export function resetWrap(): void {
  tickets = new Map()
  usedAt = new Map()
}

/** The transcript row of a command that ran with secrets: at most one per secret in ten seconds. */
export async function logUsed($: $, command: string): Promise<void> {
  const now = await $.clock.now()
  for (const [n, at] of usedAt) if (now - at >= USED_ROW_EVERY_MS) usedAt.delete(n)
  const fresh = wrappedNames(command).filter(n => !usedAt.has(n))
  for (const n of fresh) usedAt.set(n, now)
  if (fresh.length > 0) $.ui.log(usedLine(fresh))
}
