// The calls to the helper: who it is, what it holds, masking (docs/protocol.md), and the workspace.
import { type Answer, HELPER, type Listing, listingOf, parseAnswer, type Request, tooOld, updateOf, usedAsVariable } from './lib/helper.js'
import { type Level, type Secret, stricter, type Workspace } from './lib/registry.js'
import { HELPER_SETUP, OLD_TIP, PLUGIN_OLD, updateTip } from './lib/text.js'
import { type $, session } from './engine.js'

/** A call to the helper that waits for nobody: status, list, warn, mask. */
const CALL_MS = 20_000
/** The question at session start, which must not hold the session up. */
export const START_MS = 3_000

/** Remove, set_value, grant and every looser change open the helper's approval window at any level: they wait as long as a typed value does. */
export const windowMs = (): number => session.config.promptTimeoutSec * 1000 + TYPING_MARGIN_MS
/** Added to the prompt timeout for a call that opens the helper's window: typing, or the approval that may come first. */
const TYPING_MARGIN_MS = 90_000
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
  try {
    const r = await $.process.run([HELPER, 'call'], { stdin: JSON.stringify(request), timeoutMs })
    return parseAnswer(r.stdout)
  } catch {
    // The error text could carry the request; none of it is kept.
    return { ok: false, error: 'unavailable', message: 'The helper could not be started.', dead: true }
  }
}

/** True when the helper is missing, silent or not the signed program: the person must run `secret-steward setup`. */
const isDown = (a: Answer): boolean => !a.ok && (a.dead === true || a.error === 'unsigned')

/** What the model and the person are told about a refused call: the helper's own sentence, or the setup sentence when it is down. */
export const failureText = (a: Answer): string => (a.ok ? '' : isDown(a) ? HELPER_SETUP : a.message)

type Live = ({ ok: true } & Listing) | { ok: false; text: string }

/** Asks the helper who it is. Answers why it cannot be used, or undefined when it can. */
export async function helperProblem($: $, timeoutMs: number = CALL_MS): Promise<string | undefined> {
  const status = await call($, { op: 'status' }, timeoutMs)
  if (!status.ok || status['signed'] !== true) return HELPER_SETUP
  const old = tooOld(status)
  if (old !== undefined) return oldText(old)
  update = updateOf(status)
  helperVerified = true
  return undefined
}

const oldText = (side: 'plugin' | 'helper'): string => (side === 'plugin' ? PLUGIN_OLD : HELPER_SETUP)

/** One line in the chat, for the person alone, once per session and version. */
export function tellUpdate($: $): void {
  if (!session.isInteractive || update === undefined || update === updateShown) return
  updateShown = update
  $.ui.log(updateTip(update))
}

/** One line in the chat, once per session, when this session's plugin is older than the helper (D73): only the person can reload it. */
export function tellOld($: $, problem: string): void {
  if (!session.isInteractive || problem !== PLUGIN_OLD || oldShown) return
  oldShown = true
  $.ui.log(OLD_TIP)
}

/** The secrets and grants as the helper has them now, after checking that it is signed (once; again after a failure). The protocol is compared each time: `setup` can replace the helper while a session runs (D73). */
export async function listing($: $): Promise<Live> {
  const problem = helperVerified ? undefined : await helperProblem($)
  if (problem !== undefined) return { ok: false, text: problem }
  const a = await call($, { op: 'list' })
  if (!a.ok) {
    // Whatever the reason, the next call asks who the helper is: a newer one may refuse a request of this plugin.
    helperVerified = false
    return { ok: false, text: HELPER_SETUP }
  }
  const old = tooOld(a)
  if (old !== undefined) {
    helperVerified = false
    return { ok: false, text: oldText(old) }
  }
  update = updateOf(a)
  const l = listingOf(a)
  for (const s of l.secrets) seen.add(s.name)
  return { ok: true, ...l }
}

/** `text` with each value replaced by `[secret:NAME]`, by the helper. `undefined` when a named secret is locked (it could not be masked). Throws when the helper cannot answer. */
export async function maskTry($: $, names: readonly string[], text: string): Promise<string | undefined> {
  if (text === '' || names.length === 0) return text
  const a = await call($, { op: 'mask', names: [...names], text })
  if (!a.ok) throw new Error('the helper could not mask the text')
  return a['complete'] === true && typeof a['text'] === 'string' ? a['text'] : undefined
}

export const randomTicket = (): string => Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')

/** True when the helper listed this name earlier, or the command uses it as $NAME: with the helper down those are the commands to refuse. */
export const surelySecret = (command: string, name: string): boolean => seen.has(name) || usedAsVariable(command, name)

/** The strictest level of these secrets and of `extra`. */
export const strictest = (secrets: readonly Secret[], extra: readonly Level[] = []): Level => [...secrets.map(s => s.level), ...extra].reduce<Level>((a, b) => stricter(a, b), 'open')

/** Model text, masked before anyone sees it: `session.redact`, then the helper's `mask`. A locked secret cannot be masked; the redacted text alone stands (the model that wrote it never saw a value). Throws when the helper cannot answer. */
export async function maskedModelText($: $, names: readonly string[], text: string): Promise<string> {
  const redacted = await $.session.redact(text)
  return (await maskTry($, names, redacted)) ?? redacted
}

export function resetSteward(): void {
  workspace = undefined
  helperVerified = false
  update = undefined
  seen = new Set()
  updateShown = undefined
  oldShown = false
}
