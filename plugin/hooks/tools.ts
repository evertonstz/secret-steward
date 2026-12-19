// The tools the model gets (D25).
import type { ToolCallResult } from 'claude-code'
import { changeNote, type Delta } from './lib/changes.js'
import { checkDescription } from './lib/describe.js'
import { checkPrograms, isLevel, isUsable, isWeaker, type Level, widensPrograms } from './lib/registry.js'
import { checkSuggested, fingerprint } from './lib/rules.js'
import { DENIED_TEXT, ONLY_PERSON_LEVEL, ONLY_PERSON_PROGRAMS, secretLines, unknownSecret } from './lib/text.js'
import { type $, logQuietly, message, omitUndefined } from './engine.js'
import { addSecret, askGrant, changeRule, changeSecret, removeSecret } from './secrets.js'
import { currentWorkspace, listing } from './steward.js'
import { markAfterDelta, markTold } from './told.js'

// A registered tool's result is validated as a string.
const answer = (text: string) => ({ result: text, content: [{ type: 'text' as const, text }] })

/** `callId`: the call's row can show the request; none for a subagent's call. */
export async function serveTool($: $, tool: string, input: unknown, callId?: string): Promise<ToolCallResult> {
  const f = input as Record<string, unknown>
  try {
    if (tool === 'request_secret') {
      if (typeof f['base_name'] !== 'string') return answer('base_name is required: what the credential is, for example GITHUB_TOKEN.')
      // One bad rule refuses the call before any dialog.
      const suggested = checkSuggested(f['rules'])
      if ('error' in suggested) return answer(suggested.error)
      return answer((await addSecret($, f['base_name'], f['description'], 'agent', { suggested: suggested.rules, programs: f['programs'], level: f['level'], ...(callId === undefined ? {} : { callId }) })).text)
    }
    const l = await listing($)
    if (!l.ok) return answer(l.text)
    const ws = await currentWorkspace($)
    if (tool === 'list_secrets') {
      markTold(l.secrets)
      return answer(secretLines(l.secrets, l.grants, ws))
    }
    const name = f['name']
    if (typeof name !== 'string') return answer('name is required: the full secret name from list_secrets.')
    const s = l.secrets.find(x => x.name === name)
    if (s === undefined) return answer(unknownSecret(name))
    switch (tool) {
      case 'update_secret': {
        if (f['new_value'] !== undefined && typeof f['new_value'] !== 'boolean') return answer('new_value must be true or false.')
        const value = f['new_value'] === true
        let description: string | undefined
        if (f['description'] !== undefined) {
          const checked = checkDescription(f['description'])
          if ('error' in checked) return answer(checked.error)
          description = checked.text
        }
        // Claude may make a secret stricter, never looser (D44): refused here, before any dialog.
        let level: Level | undefined
        if (f['level'] !== undefined) {
          if (!isLevel(f['level'])) return answer('level must be "open", "session" or "always".')
          if (isWeaker(s.level, f['level'])) return answer(ONLY_PERSON_LEVEL)
          if (f['level'] !== s.level) level = f['level']
        }
        let programs: string[] | undefined
        if (f['programs'] !== undefined) {
          const checked = checkPrograms(f['programs'])
          if ('error' in checked) return answer(checked.error)
          if (widensPrograms(s.programs, checked.programs)) return answer(ONLY_PERSON_PROGRAMS)
          if (checked.programs.length !== s.programs.length || checked.programs.some(p => !s.programs.includes(p))) programs = checked.programs
        }
        if (description === undefined && !value && level === undefined && programs === undefined) {
          return answer(f['level'] === undefined && f['programs'] === undefined ? 'update_secret needs a new description, new_value: true, a level, programs, or several.' : `Nothing to change: ${name} already has that level and those programs.`)
        }
        const r = await changeSecret($, s, omitUndefined({ description, value, level, programs }), 'agent', true)
        if (r.ok) await markAfterDelta($, name, fingerprint(s))
        return answer(r.ok ? changeNote(omitUndefined({ kind: 'updated' as const, name, description: description !== undefined, value, level: r.level, programs })) : r.text)
      }
      case 'add_rule': {
        const kind = f['kind']
        if (kind !== 'block' && kind !== 'ask') return answer('kind must be "block" or "ask".')
        const r = await changeRule($, s, { op: 'add', kind, text: String(f['rule'] ?? '') }, 'agent', true)
        if (!r.ok) return answer(r.text)
        await markAfterDelta($, name, fingerprint(s))
        return answer(changeNote(r.delta as Delta))
      }
      case 'remove_secret': {
        const r = await removeSecret($, s, 'agent')
        return answer(r.ok ? changeNote({ kind: 'removed', name }) : r.text)
      }
      case 'request_grant': {
        if (isUsable(s, l.grants, ws)) return answer(`${name} is already usable here.`)
        const r = await askGrant($, s, 'agent')
        if (r.answer === 'approved') return answer(changeNote({ kind: 'granted', name }))
        if (r.answer === 'failed') return answer(r.text)
        return answer(r.answer === 'gone' ? unknownSecret(name) : DENIED_TEXT)
      }
    }
    return answer(`Unknown tool ${tool}.`)
  } catch (error) {
    logQuietly($, `${tool} failed: ${message(error)}`)
    // An error can come after the helper made the change: the state is unknown, so the answer says so.
    return answer('Could not finish because of an internal error; the change may be partial. Call list_secrets to see the current state.')
  }
}
