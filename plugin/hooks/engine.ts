// What every module here uses: the session's options, the decision log, deadlines and quiet error rows.
import type { EngineInterface } from 'claude-code'
import { type Config, DEFAULTS } from './lib/config.js'
import { appendLog, type LogEntry } from './lib/log.js'

export type $ = EngineInterface
const LOG = 'log'
// Module memory: lives for the session, never stored. The plugin holds no value, and no secret list either: the helper does (D63).
let writes: Promise<unknown> = Promise.resolve()

// `{ a: undefined }` is not `{}` in a stored row or a deep-equal check: drop the keys that hold nothing.
export const omitUndefined = <T extends object>(fields: T): T => Object.fromEntries(Object.entries(fields).filter(([, v]) => v !== undefined)) as T

export const message = (error: unknown): string => (error instanceof Error ? error.message : String(error))

// Error text only ever comes from our own calls; a value is never part of one: the plugin holds none.
export function logQuietly($: $, line: string): void {
  try {
    $.ui.log(line)
  } catch {
    // Nothing left to tell.
  }
}

function inOrder<T>(work: () => Promise<T>): Promise<T> {
  const run = writes.then(work, work)
  writes = run.catch(() => undefined)
  return run
}

// The store keeps only the decision log (D63).
export async function readLog($: $): Promise<LogEntry[]> {
  const value = await $.store.get(LOG)
  return Array.isArray(value) ? (value as LogEntry[]) : []
}

export function record($: $, entry: Omit<LogEntry, 'at'>): Promise<void> {
  return inOrder(async () => {
    try {
      const at = new Date(await $.clock.now()).toISOString()
      await $.store.set(LOG, appendLog(await readLog($), { at, ...entry }))
    } catch (error) {
      logQuietly($, `log write failed: ${message(error)}`)
    }
  })
}

export async function withDeadline<T>($: $, ms: number, label: string, work: Promise<T>): Promise<T> {
  return Promise.race([
    work,
    $.clock.sleep(ms).then((): never => {
      throw new Error(`${label} timed out`)
    }),
  ])
}

const JEV_KEY = 'TYPESAFE_API_KEY'
// Every Jev key a project of this session had in its settings. The engine puts the `env` of project settings in the environment, where
// such a key may stay after the session moved to another project.
let projectKeys = new Set<string>()

async function jevKeyIn($: $, source: 'user' | 'project' | 'local' | 'policy'): Promise<string | undefined> {
  const env = (await $.settings.read({ source }))['env'] as Record<string, unknown> | undefined
  const value = env?.[JEV_KEY]
  return typeof value === 'string' && value !== '' ? value : undefined
}

/** Called at session start and before each use of the key. */
export async function noteProjectKeys($: $): Promise<void> {
  for (const key of [await jevKeyIn($, 'project'), await jevKeyIn($, 'local')]) if (key !== undefined) projectKeys.add(key)
}

/**
 * The Jev key: the plugin's option, the environment, managed settings, the user's settings. Not one that a project set, as far as this
 * session saw its settings: with its own key a project could read every command that is judged.
 */
export async function apiKey($: $): Promise<string | undefined> {
  if (session.config.apiKey) return session.config.apiKey
  await noteProjectKeys($)
  const fromEnv = await $.env.get('TYPESAFE_API_KEY')
  if (fromEnv && !projectKeys.has(fromEnv)) return fromEnv
  return (await jevKeyIn($, 'policy')) ?? (await jevKeyIn($, 'user'))
}

export async function twice<T>(work: () => Promise<T>): Promise<T> {
  try {
    return await work()
  } catch {
    return work()
  }
}

export const NOTHING = 'Nothing changed.'
/** What the whole session shares: the plugin's options, and whether a person can answer. */
export const session: { config: Config; isInteractive: boolean } = { config: DEFAULTS, isInteractive: true }

export function resetEngine(): void {
  writes = Promise.resolve()
  projectKeys = new Set()
}
