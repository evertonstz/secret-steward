// The calls to the helper: who it is, what it holds (docs/protocol.md), and the workspace.
import { type Answer, HELPER, type Listing, listingOf, parseAnswer, type Request, tooOld, updateOf, usedAsVariable } from './lib/helper.js'
import type { Who, Workspace } from './lib/registry.js'
import { OLD_TIP, type Problem, problemText, updateTip } from './lib/text.js'
import { type $, session } from './engine.js'

/** A call to the helper that waits for nobody: status, list. */
const CALL_MS = 20_000
/** The question at session start, which must not hold the session up. */
export const START_MS = 3_000

/**
 * A call that opens a window. The helper ends it: one minute after the last activity in the window, nine at most. Other
 * questions may stand in line before it; the engine lets no process run longer than this.
 */
export const WINDOW_MS = 10 * 60_000
/** The workspace of the session's project root, kept until the root changes. */
let workspace: { folder: string; found: Workspace } | undefined
// A downloaded version that waits for setup, as the helper last told, and the one this session was shown.
export let update: string | undefined
let updateShown: string | undefined
let oldShown = false
// Whether `status` showed a signed helper that speaks this plugin's protocol; reset when the helper stops answering.
let helperVerified = false
// Names the helper listed earlier in this session: with the helper down, these are still known secrets.
let seen = new Set<string>()

export async function currentWorkspace($: $): Promise<Workspace> {
  // Read each time: `/cd` or a move to a worktree changes the root in the middle of a session. A `cd` in a command does not.
  const folder = await $.session.root()
  if (workspace?.folder === folder) return workspace.found
  const at = await $.vcs.detect({ path: folder }).catch(() => null)
  const found = at === null ? { root: folder, mainRoot: null } : { root: at.root, mainRoot: at.mainRoot }
  workspace = { folder, found }
  return found
}

/** One request to the helper, over `secret-steward call` (docs/protocol.md). Never throws: a helper that is missing or silent is an `unavailable` answer with `dead` set. */
export async function call($: $, request: Request, timeoutMs: number = CALL_MS): Promise<Answer> {
  const began = await $.clock.now()
  try {
    const r = await $.process.run([HELPER, 'call'], { stdin: JSON.stringify(request), timeoutMs })
    return parseAnswer(r.stdout)
  } catch {
    if ((await $.clock.now()) - began >= timeoutMs) return { ok: false, error: 'timeout', message: 'Nobody answered in time.' }
    // The error text could carry the request; none of it is kept.
    return { ok: false, error: 'unavailable', message: 'The helper could not be started.', dead: true }
  }
}

/** True when the helper is missing, silent or not the signed program: the person must run `secret-steward setup`. */
const isDown = (a: Answer): boolean => !a.ok && (a.dead === true || a.error === 'unsigned')

/** What `who` is told about a refused call: the helper's own sentence, or the setup sentence when it is down. */
export const failureText = (a: Answer, who: Who): string => (a.ok ? '' : isDown(a) ? problemText('setup', who) : a.message)

type Live = ({ ok: true } & Listing) | { ok: false; problem: Problem }

/** Asks the helper who it is. Answers why it cannot be used, or undefined when it can. */
export async function helperProblem($: $, timeoutMs: number = CALL_MS): Promise<Problem | undefined> {
  const status = await call($, { op: 'status' }, timeoutMs)
  if (!status.ok || status['signed'] !== true) return 'setup'
  const old = tooOld(status)
  if (old !== undefined) return sideToMend(old)
  update = updateOf(status)
  helperVerified = true
  return undefined
}

const sideToMend = (old: 'plugin' | 'helper'): Problem => (old === 'plugin' ? 'reload' : 'setup')

/** One line in the chat, for the person alone, once per session and version. */
export function tellUpdate($: $): void {
  if (!session.isInteractive || update === undefined || update === updateShown) return
  updateShown = update
  $.ui.log(updateTip(update))
}

/** One line in the chat, once per session, when this session's plugin is older than the helper (D73): only the person can reload it. */
export function tellOld($: $, problem: Problem): void {
  if (!session.isInteractive || problem !== 'reload' || oldShown) return
  oldShown = true
  $.ui.log(OLD_TIP)
}

/** The secrets and grants as the helper has them now, after checking that it is signed (once; again after a failure). The protocol is compared each time: `setup` can replace the helper while a session runs (D73). */
export async function listing($: $): Promise<Live> {
  const problem = helperVerified ? undefined : await helperProblem($)
  if (problem !== undefined) return { ok: false, problem }
  const a = await call($, { op: 'list' })
  if (!a.ok) {
    helperVerified = false
    // It lists without the person, so no answer in time is no helper.
    if (isDown(a) || a.error === 'timeout') return { ok: false, problem: 'setup' }
    // A newer helper may refuse a request of this plugin: ask who it is, before its own sentence is passed on.
    return { ok: false, problem: (await helperProblem($)) ?? { said: a.message } }
  }
  const old = tooOld(a)
  if (old !== undefined) {
    helperVerified = false
    return { ok: false, problem: sideToMend(old) }
  }
  update = updateOf(a)
  const l = listingOf(a)
  for (const s of l.secrets) seen.add(s.name)
  return { ok: true, ...l }
}

export const randomTicket = (): string => Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')

/** True when the helper listed this name earlier, or the command uses it as $NAME: with the helper down those are the commands to refuse. */
export const surelySecret = (command: string, name: string): boolean => seen.has(name) || usedAsVariable(command, name)

export function resetSteward(): void {
  workspace = undefined
  helperVerified = false
  update = undefined
  seen = new Set()
  updateShown = undefined
  oldShown = false
}
