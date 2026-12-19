// Claude's request for a new secret, drawn on the call's own row until the request is answered (D72).
import { type Requested, requestDialog, type RequestView, requestView, underBox } from './lib/request.js'
import type { Dialog } from './lib/dialogs.js'
import { boxFirst, redraw } from './approval.js'
import { type $, session } from './engine.js'

/** `surfaces` are the ones that drew the box, so a dialog on a surface that drew none holds the whole request. */
export type OpenRequest = { question: string; short: string; view: RequestView; surfaces: Set<string>; drawn: () => void }
// Invariant: one entry per request that waits for the person, by the id of its call, deleted when the request ends, however it ends.
let open = new Map<string, OpenRequest>()

/**
 * The dialog of the request, once its box had time to be drawn. `callId`: the call whose row gets the box; none for a subagent's, whose
 * row the person may not see. The box stays until the caller ends it with `closeRequest`.
 */
export async function showRequest($: $, r: Requested, callId: string | undefined): Promise<Dialog> {
  const dialog = requestDialog(r)
  if (callId === undefined || !session.isInteractive) return dialog
  let drawn!: () => void
  const boxDrawn = new Promise<void>(done => (drawn = done))
  open.set(callId, { question: dialog.question, short: underBox(r), view: requestView(r), surfaces: new Set(), drawn })
  redraw($)
  await boxFirst($, boxDrawn)
  return dialog
}

export function closeRequest($: $, callId: string | undefined): void {
  if (callId !== undefined && open.delete(callId)) redraw($)
}

export const openRequest = (callId: string): OpenRequest | undefined => open.get(callId)

/** The question a request's dialog draws on `surface`: short under its box, else undefined and the whole one stands. */
export function requestQuestion(question: unknown, surface: string): string | undefined {
  for (const r of open.values()) if (r.question === question) return r.surfaces.has(surface) ? r.short : undefined
  return undefined
}

export function markRequestDrawn($: $, r: OpenRequest, surface: string): void {
  if (r.surfaces.has(surface)) return
  r.surfaces.add(surface)
  r.drawn()
  redraw($)
}

export function resetRequest(): void {
  open = new Map()
}
