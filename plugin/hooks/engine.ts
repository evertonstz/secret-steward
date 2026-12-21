// What every module here uses: quiet error rows, whether a person is at this session, and whether it only checks a command.
import type { EngineInterface } from 'claude-code'

export type $ = EngineInterface

// `{ a: undefined }` is not `{}` in a request or a deep-equal check: drop the keys that hold nothing.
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

/** Whether a person is at this session: without one, nobody is told of an update or an old plugin. */
export const session: { isInteractive: boolean } = { isInteractive: true }

/**
 * True in the Claude Code that the helper starts to check a command. This plugin is managed, so it loads there too: it must tell that
 * model nothing about secrets, and ask the helper nothing while the helper waits for it. Only what speaks on its own asks this: the
 * guards of a command stay on whatever a variable says.
 */
export async function isChecking($: $): Promise<boolean> {
  return (await $.env.get('SECRET_STEWARD_CHECK')) === '1'
}
