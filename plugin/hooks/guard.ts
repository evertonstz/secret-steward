// What a shell command may not do around the helper, and what Claude Code's own rules say of the command the model wrote.
// Whether the command is safe for its secrets is the helper's to check, when it runs (D77).
import { KEYCHAIN_READ, mentionsHelper, unwrapCommand } from './lib/helper.js'
import { HELPER_MENTION, keychainReason } from './lib/text.js'
import type { $ } from './engine.js'
import { tickets } from './wrap.js'

// A command names a secret (tool.call, tool.run), or touches the store, the helper or one of its names (tool.check).
export const CHECK_PROBE = /claude-secret-input|secret-steward|\bsecurity\b|\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/

// The model's commands this plugin is asking Claude Code's own rules about right now: its own hook passes those through (no recursion).
export let probing = new Map<string, number>()

/** The engine's verdict on the call, or a stricter one. */
export type Verdict = { decision: 'allow' | 'ask' | 'deny'; reason?: string }
export type Tighter = { decision: 'ask' | 'deny'; reason: string }

export const PROBE_FAILED = 'secret-steward: could not ask Claude Code whether its own rules allow the command this call runs; approve only if it should run.'

/**
 * The verdict of the engine's own rules (permission rules, modes, `tool.check` hooks) for the model's own command: the wrapper hides it
 * from them. A failed probe is an ask. PreToolUse hooks are not asked: `$.tool.check` runs none, so those see only the wrapped command.
 */
async function probeOriginal($: $, original: string): Promise<Verdict> {
  probing.set(original, (probing.get(original) ?? 0) + 1)
  try {
    const r = await $.tool.check({ tool: 'Bash', input: { command: original } })
    return { decision: r.decision, ...(r.reason === undefined ? {} : { reason: r.reason }) }
  } catch {
    return { decision: 'ask', reason: PROBE_FAILED }
  } finally {
    const left = (probing.get(original) ?? 1) - 1
    if (left <= 0) probing.delete(original)
    else probing.set(original, left)
  }
}

/** The answer of `tool.check` for one shell call, or undefined when the engine's answer stands. It never answers `allow`. */
export async function guardCommand($: $, command: string, tool: 'Bash' | 'Monitor'): Promise<Tighter | undefined> {
  const run = tool === 'Bash' ? unwrapCommand(command) : undefined
  let original = command
  if (run !== undefined) {
    const made = tickets.get(run.ticket)
    // A wrapper with a ticket the plugin did not make, or one that was changed after it was made, is somebody else's call of the helper.
    if (made === undefined || made.wrapped !== command) return { decision: 'deny', reason: HELPER_MENTION }
    original = made.command
  }
  if (mentionsHelper(original)) return { decision: 'deny', reason: HELPER_MENTION }
  if (run !== undefined) {
    const own = await probeOriginal($, original)
    if (own.decision === 'deny') return { decision: 'deny', reason: own.reason ?? "denied by Claude Code's own rules" }
    if (own.decision === 'ask') return { decision: 'ask', reason: own.reason ?? PROBE_FAILED }
  }
  // Reading the secret store by hand goes past the helper, so the helper cannot ask about it.
  return KEYCHAIN_READ.test(original) ? { decision: 'ask', reason: keychainReason() } : undefined
}

export function resetGuard(): void {
  probing = new Map()
}
