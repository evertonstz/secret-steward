export const LOG_MAX = 200
const WHY_MAX = 200

/** The numbers behind one rule's part in a decision. */
export type RuleLog = { rule: string; jev?: number; haiku?: string }

/** One decision. Holds names, numbers and short reasons; never a secret value. */
export type LogEntry = {
  at: string
  kind: 'check' | 'grant' | 'scrub' | 'request' | 'update' | 'remove' | 'command' | 'error'
  names: string[]
  outcome: string
  jev?: number
  haiku?: string
  why?: string
  /** Whether the ask carried a risk digest. The entry never holds its text; the transcript row does. */
  digest?: boolean
  /** Per rule that refused or stopped the command: `NAME#id`, Jev's probability and Haiku's verdict. Never rule text or command. */
  rules?: RuleLog[]
  /** Jev's `foreign_host`, on an unrelated-host refusal. */
  foreign?: number
}

export function appendLog(log: readonly LogEntry[], entry: LogEntry): LogEntry[] {
  const kept = entry.why === undefined ? entry : { ...entry, why: entry.why.slice(0, WHY_MAX) }
  return [...log, kept].slice(-LOG_MAX)
}

/** One log entry as a line of `/secret log`. */
export function logLine(l: LogEntry): string {
  const rules = l.rules?.map(r => `${r.rule}(jev=${r.jev ?? '-'},haiku=${r.haiku ?? '-'})`).join(' ')
  const parts = [
    `${l.at} ${l.kind} ${l.names.join(',')} ${l.outcome}`,
    l.jev === undefined ? '' : ` jev=${l.jev}`,
    l.haiku === undefined ? '' : ` haiku=${l.haiku}`,
    l.foreign === undefined ? '' : ` foreign=${l.foreign}`,
    rules === undefined ? '' : ` rules=${rules}`,
    l.why === undefined ? '' : ` (${l.why})`,
  ]
  return parts.join('')
}
