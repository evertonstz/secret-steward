// Registers the hooks; what they do lives in the modules beside this file. A function that takes `$` and is imported must be a
// `function` declaration: the loader follows `$` into nothing else.
import type { Register, ToolCallResult } from 'claude-code'
import { unwrapCommand } from './lib/helper.js'
import { listRows } from './lib/list.js'
import { NAME_PROBE } from './lib/names.js'
import { usable } from './lib/registry.js'
import { autoModeReason, helperSection, promptSection, toolFull, TOOLS, updateTip } from './lib/text.js'
import { drawList, drawTip } from './card.js'
import { type $, isChecking, logQuietly, message, session } from './engine.js'
import { CHECK_PROBE, guardCommand, PROBE_FAILED, probing, resetGuard } from './guard.js'
import { answerCommand, lastAnswer, resetSlash } from './slash.js'
import { currentWorkspace, helperProblem, listing, resetSteward, START_MS, tellOld, tellUpdate, update } from './steward.js'
import { markTold, resetTold, staleNotes, told } from './told.js'
import { serveTool } from './tools.js'
import { injectBash, logUsed, refuseMonitor, resetWrap } from './wrap.js'

const PLUGIN = 'secret-steward'
// The runtime matcher holds the command regex; its type is the plain Bash matcher, because narrowing every
// tool's input on a `command` key is a type instantiation too deep for tsc (TS2589).
const BASH_NAMED = { tool: 'Bash', command: NAME_PROBE } as unknown as { tool: 'Bash' }

async function start($: $): Promise<void> {
  for (const t of TOOLS) {
    try {
      await $.tool.register({ name: t.name, description: t.description, inputSchema: t.inputSchema, isDeferred: false })
    } catch (error) {
      logQuietly($, `registering ${t.name} failed: ${message(error)}`)
    }
  }
  try {
    await $.command.register({ name: 'secret', description: 'Your stored secrets: add, see and limit them (never shows a value)', argumentHint: 'list | add | level | programs | rule | checkers | help' })
  } catch (error) {
    logQuietly($, `command registration failed: ${message(error)}`)
  }
}

export const register: Register = on => {
  session.isInteractive = true
  resetSteward()
  resetGuard()
  resetTold()
  resetWrap()
  resetSlash()

  on('session.start', async ($, e, next) => {
    session.isInteractive = e.isInteractive
    if (await isChecking($)) return next(e)
    try {
      await start($)
    } catch (error) {
      logQuietly($, `start failed: ${message(error)}`)
    }
    // The quick question only: `list` may open the store, and nobody asked for a secret yet.
    if (session.isInteractive && (await helperProblem($, START_MS)) === undefined) tellUpdate($)
    return next(e)
  }).catch(($, e, next) => next(e))

  on('prompt.compose', async ($, e, next) => {
    const r = await next(e)
    try {
      if (await isChecking($)) return r
      const l = await listing($)
      if (!l.ok) return { sections: [...r.sections, { id: 'secret-steward:secrets', scope: 'session' as const, text: helperSection(l.problem) }] }
      const here = usable(l.secrets, l.grants, await currentWorkspace($))
      // Only a name the session has no entry for: a render for a subagent, or a re-render the conversation never saw, must not count as telling it.
      markTold(here.filter(s => !told.has(s.name)))
      return { sections: [...r.sections, { id: 'secret-steward:secrets', scope: 'session' as const, text: promptSection(here) }] }
    } catch (error) {
      logQuietly($, `prompt section failed: ${message(error)}`)
      return r
    }
  }).catch(($, e, next) => next(e))

  // A secret's description, rules, level or programs changed since this session was told (another session, a reload): one note says so (D27). Failure passes through.
  on('prompt.submit', async ($, e, next) => {
    try {
      if (await isChecking($)) return next(e)
      const l = await listing($)
      if (l.ok) {
        tellUpdate($)
        await staleNotes($, usable(l.secrets, l.grants, await currentWorkspace($)), false)
      } else tellOld($, l.problem)
    } catch (error) {
      logQuietly($, `stale check failed: ${message(error)}`)
    }
    return next(e)
  }).catch(($, e, next) => next(e))

  // Fails closed where the helper is down (D56): a command that surely names a secret is refused. Any other failure passes through.
  // @ts-ignore TS2589: tsc 5.6 gives up narrowing the Bash tool.call type here; the engine's own check (claude plugin validate) passes.
  on('tool.call', BASH_NAMED, ($, e, next) => injectBash($, e as never, next as never)).catch(($, e, next) => next(e))

  // Monitor never gets a secret: its command is not wrapped, so a failure here lets it run without the value.
  on('tool.call', { ...BASH_NAMED, tool: 'Monitor' } as unknown as { tool: 'Bash' }, async ($, e, next) => (await refuseMonitor($, e.command)) ?? next(e)).catch(($, e, next) => next(e))

  // The engine's verdict comes first and a deny stands: the plugin only tightens it. A guard that fails asks.
  for (const tool of ['Bash', 'Monitor'] as const) {
    on('tool.check', { tool, input: { command: CHECK_PROBE } }, async ($, e, next) => {
      const command = (e.input as { command?: unknown }).command
      // Our own `$.tool.check` of the model's command, for the engine's rules: our guard would ask itself forever.
      if (next.origin.plugin === PLUGIN && probing.has(command as string)) return next(e)
      const engine = await next(e)
      if (engine.decision === 'deny' || typeof command !== 'string') return engine
      return (await guardCommand($, command, tool)) ?? engine
    }).catch(() => ({ decision: 'ask' as const, reason: PROBE_FAILED }))
  }

  // Auto mode reviewed the model's call, not the one a hook rewrote, and refuses the rewritten one: it goes to
  // the person instead. Answering allow would skip auto mode's review of the whole command.
  on('tool.judge', { tool: 'Bash', input: { command: NAME_PROBE } }, async ($, e, next) => {
    const command = (e.input as { command?: unknown }).command
    if (typeof command !== 'string') return next(e)
    const run = unwrapCommand(command)
    if (run === undefined || run.names.length === 0) return next(e)
    return { decision: 'ask' as const, reason: autoModeReason(run.names) }
  }).catch(($, e, next) => next(e))

  on('tool.run', BASH_NAMED, async ($, e, next) => {
    const r: ToolCallResult = await next(e)
    // After the call: a deny means the shell never started. An error result means it did, so it counts as used.
    // The helper masks the output itself; nothing is scrubbed here.
    try {
      if (r.deny === undefined) await logUsed($, e.command)
    } catch (error) {
      logQuietly($, `used line failed: ${message(error)}`)
    }
    return r
  }).catch(($, e, next) => next(e))

  // The generated types know only a registered tool's literal name; the runtime matcher is a plain string, so it is cast
  // (and the cast avoids a type instantiation too deep for tsc, TS2589).
  for (const t of TOOLS) on('tool.run', { tool: toolFull(t.name) } as unknown as { tool: 'Bash' }, ($, e) => serveTool($, t.name, e))

  on('command.run', { command: 'secret' }, async ($, e) => {
    try {
      return { text: await answerCommand($, e.args, e.origin?.kind === 'composer') }
    } catch (error) {
      logQuietly($, `command failed: ${message(error)}`)
      return { text: 'secret-steward: the command failed and the change may be partial. Run /secret list to see the current state.' }
    }
  })

  // Colours and the reminder of an update are for the person only: the row's stored text, which the model reads, is untouched.
  on('ui.render', { component: 'CommandOutput' }, async ($, e, next) => {
    if (e.props.command !== 'secret' || e.props.isErrored) return next(e)
    const text = e.props.text.replace(/^secret-steward: /, '')
    const rows = listRows(text)
    const row = rows === undefined ? await next(e) : drawList($, e, rows)
    return update === undefined || text !== lastAnswer?.replace(/^secret-steward: /, '') ? row : drawTip($, e, updateTip(update), row)
  }).catch(($, e, next) => next(e))
}
