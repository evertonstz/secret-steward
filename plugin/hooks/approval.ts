// The plugin's own approval dialog (D31): the question, the card above it and the box on the call's row.
import { boxQuestion, boxRows, type Card, cardFor, type CardRow, cleanWords, commandView, deniedReason, fitsDialog, fullQuestion, type Said, shortQuestion, withCommand, WORDS_MAX } from './lib/card.js'
import { LABELS } from './lib/dialogs.js'
import { type Digest, digestRow } from './lib/digest.js'
import type { Unread } from './lib/files.js'
import type { Secret } from './lib/registry.js'
import { askCauses, DISMISSED_TEXT } from './lib/text.js'
import { visible } from './lib/visible.js'
import { type $, logQuietly, message, omitUndefined, record, session } from './engine.js'
import type { AskRule } from './judging.js'
import { call, maskedModelText, maskTry } from './steward.js'

const ASK_NO = LABELS.dontRun
const ASK_YES = LABELS.runOnce
// The id of the main loop's running turn (D31): a dismissed approval dialog ends it. Never a subagent's.
let mainTurn: string | undefined
// Approval dialogs open now, by their full question: the card is drawn only for one of these. `ids`: the open calls that asked it
// (two calls can ask the same text). `short` is the question under the card; with the box on the row, `command` is drawn in colour above the question.
let pending = new Map<string, { card: Card; short: string; boxed: string; command: string; ids: Set<string>; drawn: boolean }>()
// Invariant: one entry per call whose own dialog is open, deleted when it closes, however it closes. `rows` are drawn on that call's
// transcript row; `surfaces` are the ones that drew them, so the dialog on a surface that drew no box keeps its card.
type Box = { rows: CardRow[]; surfaces: Set<string>; drawn: () => void }
let boxes = new Map<string, Box>()
// The calls whose box stays while the helper waits for a touch (`always`): deleted when the call has run, or when the next main turn starts.
let waitBoxes = new Set<string>()

// The row outlives the dialog, so the transcript shows what the person was told.
function logDigest($: $, names: readonly string[], digest: Digest): void {
  try {
    $.ui.log(`${names.join(', ')}: ${digestRow(digest)}`)
  } catch (error) {
    logQuietly($, `digest row failed: ${message(error)}`)
  }
}

/** What the own approval dialog (D31) needs about an `ask`: the causes behind its reason, and the command as the engine will run it. */
type AskCase = {
  names: string[]
  command: string
  secrets: Secret[]
  leak?: { why?: string }
  rules: AskRule[]
  keychain: boolean
  couldNot?: 'leak' | 'rules' | 'both'
  digest?: Digest
  /** The scripts of the command that no check read. */
  unread?: Unread[]
}
export type CheckAnswer = { decision: 'ask' | 'deny'; reason: string; ask?: AskCase } | undefined

/** The person's typed words, masked for the model: redacted, then masked by the helper; a locked secret leaves the redacted text alone (they are the person's own words). */
async function typedWords($: $, names: readonly string[], typed: string): Promise<Said | undefined> {
  try {
    // The raw text is masked first: collapsing white space or dropping a zero-width character could break a value's match, or make one.
    const flat = cleanWords(await maskedModelText($, names, typed))
    if (flat === '') return undefined
    return { words: (await maskedModelText($, names, flat)).slice(0, WORDS_MAX) }
  } catch {
    return 'lost'
  }
}

/** One decision of the dialog, written once. `why` says the person typed an answer; the words are never logged. */
function recordAnswer($: $, names: readonly string[], outcome: 'approved' | 'denied' | 'dismissed', typed: boolean): Promise<void> {
  return record($, omitUndefined({ kind: 'check' as const, names: [...names], outcome, why: typed ? 'with a message' : undefined }))
}

/** What the box and the card draw for an ask: the case with the secret behind each rule's author. */
function viewOf(c: AskCase, hidden?: number) {
  return { ...c, rules: c.rules.map(r => ({ ...r, by: c.secrets.find(s => s.name === r.name)?.rules.find(x => x.id === r.id)?.by })), ...(hidden === undefined ? {} : { hidden }) }
}

/**
 * A command as a dialog draws it: each value masked by the helper, then nothing hidden (`visible`), then a long one cut. A locked secret
 * cannot be masked, and the command stays as Claude wrote it (the transcript already holds it). Not `session.redact`: it also hides
 * `Bearer $NAME`, and the person must see what they approve. Throws when the helper cannot answer.
 */
export async function shownCommand($: $, names: readonly string[], command: string): Promise<{ shown: string; hidden: number }> {
  return commandView(visible((await maskTry($, names, command)) ?? command, 'command'))
}

/**
 * Asks the person in the plugin's own dialog. Approval answers undefined (the engine's answer stands); a refusal tells the agent
 * what stopped it and to carry on; a dismissed dialog also ends the main turn. Throws only before the dialog opens, so the caller falls back to the native ask.
 */
async function askPerson($: $, c: AskCase, reason: string, agentId: string | undefined, id: string): Promise<CheckAnswer> {
  const { shown, hidden } = await shownCommand($, c.names, c.command)
  const view = viewOf(c, hidden)
  const card = cardFor(view)
  // Built before anything is registered: a throw here leaves no entry behind.
  const rows = agentId === undefined ? boxRows(view) : undefined
  const full = fullQuestion(reason, shown)
  const entry = pending.get(full) ?? { card, short: shortQuestion(shown, card.rest), boxed: boxQuestion(view), command: shown, ids: new Set<string>(), drawn: false }
  entry.ids.add(id)
  pending.set(full, entry)
  // A subagent's call gets no box and no wait: the person may not have its row on screen, so its dialog keeps the card.
  let boxDrawn: Promise<void> | undefined
  if (rows !== undefined) {
    let drawn!: () => void
    boxDrawn = new Promise<void>(r => (drawn = r))
    boxes.set(id, { rows, surfaces: new Set(), drawn })
    redraw($)
  }
  // Idempotent: the catch closes before its own awaits, so the box goes at once; `finally` closes every other path.
  const close = () => {
    entry.ids.delete(id)
    if (entry.ids.size === 0 && pending.get(full) === entry) pending.delete(full)
    if (boxes.delete(id)) redraw($)
  }
  let choice: string
  try {
    if (boxDrawn !== undefined) await boxFirst($, boxDrawn)
    choice = await $.ui.ask(full, { options: [ASK_NO, ASK_YES], header: 'Secret' })
  } catch {
    close()
    // A rejection before the dialog was drawn is no dismissal: it never opened (another hook refused it, an engine error). The person is asked natively.
    if (!entry.drawn) {
      try {
        $.ui.log('the approval dialog could not open; the native ask is used', { to: 'debug' })
      } catch {
        // Nothing left to tell.
      }
      throw new Error('the approval dialog could not open')
    }
    await recordAnswer($, c.names, 'dismissed', false)
    if (agentId === undefined && mainTurn !== undefined) {
      try {
        await $.turn.abort({ turnId: mainTurn })
      } catch (error) {
        logQuietly($, `abort failed: ${message(error)}`)
      }
    }
    return { decision: 'deny', reason: DISMISSED_TEXT }
  } finally {
    close()
  }
  if (choice === ASK_YES) {
    await recordAnswer($, c.names, 'approved', false)
    return undefined
  }
  const said = choice === ASK_NO ? undefined : await typedWords($, c.names, choice)
  await recordAnswer($, c.names, 'denied', said !== undefined)
  return { decision: 'deny', reason: deniedReason({ causes: askCauses(c), ...(said === undefined ? {} : { said }), secrets: c.secrets }) }
}

/**
 * A dialog that opens before the row has its box draws the short card first and then shrinks; in a real terminal that leaves blank rows
 * and pushes the box out of a small window. So the dialog waits for the box, at most BOX_WAIT_MS: past that, or when the clock fails,
 * it opens anyway and keeps the card. Never throws.
 */
const BOX_WAIT_MS = 300

export async function boxFirst($: $, drawn: Promise<void>): Promise<void> {
  try {
    await Promise.race([drawn, $.clock.sleep(BOX_WAIT_MS)])
  } catch {
    // The dialog opens with the card.
  }
}

export type CheckEvent = { approver?: string; agentId?: string; tool_use_id?: string }

/** Asks the engine to draw its `ui.render` components again; a failure here never changes an answer. */
export function redraw($: $): void {
  try {
    $.ui.invalidate('ui.render')
  } catch (error) {
    logQuietly($, `redraw failed: ${message(error)}`)
  }
}

/**
 * The own dialog replaces the native ask only where a person answers and the engine itself would not ask (approving ours must not skip its question).
 * The summary row of a real call comes once: after the answer when the own dialog was used (its box or card already says it), else before the native ask.
 */
export async function settle($: $, e: CheckEvent, engine: string, answer: CheckAnswer, live: boolean): Promise<CheckAnswer> {
  if (answer === undefined || answer.ask === undefined) return answer
  const { ask, ...native } = answer
  const summary = () => {
    if (live && ask.digest !== undefined) logDigest($, ask.names, ask.digest)
  }
  const id = e.tool_use_id
  try {
    if (!live || id === undefined || !session.isInteractive || e.approver !== 'person' || engine !== 'allow') return native
    return await askPerson($, ask, answer.reason, e.agentId, id)
  } catch (error) {
    logQuietly($, `approval dialog failed: ${message(error)}`)
    return native
  } finally {
    summary()
  }
}

/** Tells the helper the checks of this run are done, with what they found (an empty list when nothing). A failure is not fatal: the helper's window then says the checks did not run. */
export async function warn($: $, ticket: string, warnings: string[]): Promise<void> {
  const a = await call($, { op: 'warn', ticket, warnings })
  if (!a.ok) logQuietly($, `warn failed: ${a.message}`)
}

/** Draws the red rows on the call's own row while the helper waits for a touch (`always`): the dialog is not used for these. */
export function showWhileWaiting($: $, e: CheckEvent, ask: AskCase): void {
  const id = e.tool_use_id
  if (id === undefined || id === '' || e.agentId !== undefined) return
  boxes.set(id, { rows: boxRows(viewOf(ask)), surfaces: new Set(), drawn: () => undefined })
  waitBoxes.add(id)
  redraw($)
}

export function stopWaiting($: $, id: string | undefined): void {
  if (id === undefined || !waitBoxes.delete(id)) return
  boxes.delete(id)
  redraw($)
}

export function resetApproval(): void {
  mainTurn = undefined
  pending = new Map()
  boxes = new Map()
  waitBoxes = new Set()
}

/** A new turn of the main loop. Boxes left by calls that never ran (denied after the check) go with the turn that made them. */
export function mainTurnStarted($: $, turnId: string): void {
  mainTurn = turnId
  for (const id of [...waitBoxes]) stopWaiting($, id)
}

/**
 * The dialog of ours whose whole question is `question`, as `surface` draws it: no card when every open call's row has its box there,
 * since the box says why. `command`: it fits into the dialog in colour; else the question holds it. One of the two always does.
 */
export function openDialog(question: unknown, surface: string): { question: string; card?: Card; command?: string } | undefined {
  const open = typeof question === 'string' ? pending.get(question) : undefined
  if (open === undefined) return undefined
  open.drawn = true
  const isBoxed = open.ids.size > 0 && [...open.ids].every(id => boxes.get(id)?.surfaces.has(surface) === true)
  if (!isBoxed) return { question: open.short, card: open.card }
  return fitsDialog(open.command, surface) ? { question: open.boxed, command: open.command } : { question: withCommand(open.boxed, open.command) }
}

/** The box under the row of a call that waits for the person. */
export const openBox = (id: string): Box | undefined => boxes.get(id)

export function markBoxDrawn($: $, box: Box, surface: string): void {
  if (box.surfaces.has(surface)) return
  box.surfaces.add(surface)
  box.drawn()
  redraw($)
}
