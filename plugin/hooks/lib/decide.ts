import { JEV_ASK_AT_LEAST, JEV_RUN_AT_MOST, type Label } from './judges.js'

/** Jev's probability that the command leaks: clear cases skip Haiku (D8). */
export function afterJev(p: number): 'run' | 'ask' | 'haiku' {
  if (p <= JEV_RUN_AT_MOST) return 'run'
  if (p >= JEV_ASK_AT_LEAST) return 'ask'
  return 'haiku'
}

/** Haiku's label: only a clear `use` runs; unsure asks the person (D8). */
export const afterHaiku = (label: Label): 'run' | 'ask' => (label === 'use' ? 'run' : 'ask')
