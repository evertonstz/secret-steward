// What the model was told about each secret, and the notes that keep it current (D27).
import { changeNote, type Delta } from './lib/changes.js'
import type { Secret } from './lib/registry.js'
import { fingerprint, staleNote, unseenNote } from './lib/rules.js'
import { type $, logQuietly, message } from './engine.js'
import { listing } from './steward.js'

// What the model was last told about each secret: name -> fingerprint of its description, rules, level and programs (D27).
export let told = new Map<string, string>()

/** True when the note went into the session; a caller that must not repeat a note marks it told only then. */
export async function reminder($: $, text: string): Promise<boolean> {
  try {
    const r = await $.session.append({ message: { type: 'user', content: [{ type: 'text', text: `secret-steward: ${text}` }] } })
    // A hook above can refuse the row: the call then resolves to { deny } and nothing was stored.
    if (r.deny !== undefined) {
      logQuietly($, `reminder refused: ${r.deny.slice(0, 100)}`)
      return false
    }
    return true
  } catch (error) {
    logQuietly($, `reminder failed: ${message(error)}`)
    return false
  }
}

/** The model has been told these secrets as they are now (a tool answer, a note, the prompt section). */
export function markTold(secrets: readonly Secret[]): void {
  for (const s of secrets) told.set(s.name, fingerprint(s))
}

/** After a delta note: the model now has the full state only if it had the state from just before the change. Otherwise `told` stays, and the stale note follows. */
export async function markAfterDelta($: $, name: string, before: string | undefined): Promise<void> {
  if (before === undefined || told.get(name) === before) await markNamed($, name)
}

async function markNamed($: $, ...names: string[]): Promise<void> {
  const l = await listing($)
  if (l.ok) markTold(l.secrets.filter(s => names.includes(s.name)))
}

/** Appends one note per secret whose description, rules, level or programs differ from what the session was told (D27). `unseen`: a name never told counts too (after a plugin reload). */
export async function staleNotes($: $, candidates: readonly { name: string }[], unseen: boolean): Promise<void> {
  try {
    const l = await listing($)
    if (!l.ok) return
    for (const c of candidates) {
      const s = l.secrets.find(x => x.name === c.name)
      if (s === undefined) continue
      const was = told.get(s.name)
      if (was === fingerprint(s) || (was === undefined && !unseen)) continue
      // Marked only once the note is in: a failed append is tried again next time.
      if (await reminder($, was === undefined ? unseenNote(s) : staleNote(s))) told.set(s.name, fingerprint(s))
    }
  } catch (error) {
    logQuietly($, `stale note failed: ${message(error)}`)
  }
}

/**
 * The person's own change is told to the model in a note; one that came from elsewhere answers the delta and appends nothing (D25).
 * `before`: the secrets as they were, for the fingerprint the model was last told.
 */
export async function tell($: $, before: readonly Secret[], delta: Delta, done: string, fromPerson: boolean): Promise<string> {
  const was = (() => {
    const b = before.find(x => x.name === delta.name)
    return b === undefined ? undefined : fingerprint(b)
  })()
  if (!fromPerson) {
    await markAfterDelta($, delta.name, was)
    return changeNote(delta)
  }
  // Marked only once the note is in; a refused append is told by the stale note on the next prompt.
  if (await reminder($, changeNote(delta))) await markAfterDelta($, delta.name, was)
  return done
}

export function resetTold(): void {
  told = new Map()
}
