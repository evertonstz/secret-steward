// The tools the model gets (D25).
import type { ToolCallResult } from 'claude-code'
import { changeNote } from './lib/changes.js'
import { isLevel, isUsable, isWeaker, type Level, programsOf, widensPrograms } from './lib/registry.js'
import { fingerprint, suggestedOf } from './lib/rules.js'
import { ONLY_PERSON_LEVEL, ONLY_PERSON_PROGRAMS, problemText, secretLines, unknownSecret } from './lib/text.js'
import { type $, logQuietly, message, omitUndefined } from './engine.js'
import { addSecret, allowHere, change, changeRule } from './secrets.js'
import { currentWorkspace, listing } from './steward.js'
import { markAfterDelta, markTold } from './told.js'

// A registered tool's result is validated as a string.
const answer = (text: string) => ({ result: text, content: [{ type: 'text' as const, text }] })

export async function serveTool($: $, tool: string, input: unknown): Promise<ToolCallResult> {
  const f = input as Record<string, unknown>
  try {
    if (tool === 'request_secret') {
      if (typeof f['base_name'] !== 'string') return answer('base_name is required: what the credential is, for example GITHUB_TOKEN.')
      const suggested = suggestedOf(f['rules'])
      if ('error' in suggested) return answer(suggested.error)
      return answer((await addSecret($, f['base_name'], f['description'], 'agent', { suggested: suggested.rules, programs: f['programs'], level: f['level'] })).text)
    }
    const l = await listing($)
    if (!l.ok) return answer(problemText(l.problem, 'agent'))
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
          if (typeof f['description'] !== 'string') return answer('description must be a string.')
          if (f['description'].trim() !== s.description) description = f['description'].trim()
        }
        // Claude may make a secret stricter, never looser (D44): the helper refuses it too.
        let level: Level | undefined
        if (f['level'] !== undefined) {
          if (!isLevel(f['level'])) return answer('level must be "open", "session" or "always".')
          if (isWeaker(s.level, f['level'])) return answer(ONLY_PERSON_LEVEL)
          if (f['level'] !== s.level) level = f['level']
        }
        let programs: string[] | undefined
        if (f['programs'] !== undefined) {
          const checked = programsOf(f['programs'])
          if ('error' in checked) return answer(checked.error)
          if (widensPrograms(s.programs, checked.programs)) return answer(ONLY_PERSON_PROGRAMS)
          if (checked.programs.length !== s.programs.length || checked.programs.some(p => !s.programs.includes(p))) programs = checked.programs
        }
        if (description === undefined && !value && level === undefined && programs === undefined) {
          return answer(['description', 'level', 'programs'].every(k => f[k] === undefined) ? 'update_secret needs a new description, new_value: true, a level, programs, or several.' : `Nothing to change: ${name} is like that already.`)
        }
        const r = await change($, omitUndefined({ op: 'edit' as const, name, by: 'agent' as const, description, level, programs, newValue: value ? true : undefined }), 'agent')
        if (r.ok) await markAfterDelta($, name, fingerprint(s))
        return answer(r.ok ? changeNote(omitUndefined({ kind: 'updated' as const, name, description: description !== undefined, value, level, programs })) : r.text)
      }
      case 'add_rule': {
        const kind = f['kind']
        if (kind !== 'block' && kind !== 'ask') return answer('kind must be "block" or "ask".')
        if (typeof f['rule'] !== 'string') return answer('rule must be a string: say what must not happen, or what needs the person.')
        const r = await changeRule($, s, { op: 'add', kind, text: f['rule'] }, 'agent')
        if (!r.ok) return answer(r.text)
        await markAfterDelta($, name, fingerprint(s))
        return answer(changeNote(r.delta))
      }
      case 'remove_secret': {
        const r = await change($, { op: 'remove', name, by: 'agent' }, 'agent')
        return answer(r.ok ? changeNote({ kind: 'removed', name }) : r.text)
      }
      case 'request_grant': {
        if (isUsable(s, l.grants, ws)) return answer(`${name} is already usable here.`)
        const r = await allowHere($, name, 'agent')
        return answer(r.ok ? changeNote({ kind: 'granted', name }) : r.text)
      }
    }
    return answer(`Unknown tool ${tool}.`)
  } catch (error) {
    logQuietly($, `${tool} failed: ${message(error)}`)
    // An error can come after the helper made the change: the state is unknown, so the answer says so.
    return answer('Could not finish because of an internal error; the change may be partial. Call list_secrets to see the current state.')
  }
}
