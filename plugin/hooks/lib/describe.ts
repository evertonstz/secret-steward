import { hides } from './visible.js'

export const DESCRIPTION_MAX = 160

/** What the model reads in the tool description: how to write the description of a secret (D18, D19). */
export const DESCRIPTION_GUIDE =
  'description: one line, at most 160 characters, saying what the credential is for and which service it belongs to, so a later session knows when to use it. How it may be used (a branch it must not touch, a host it must not reach) goes in a rule, not here: call add_rule. Example: "GitHub token with repo scope for the plugins-monorepo; use for gh and the GitHub API." Never put the value, a fragment of it or an example of its shape in the description.'

// Shapes of common credentials, and any long unbroken run that no sentence holds.
export const SECRET_SHAPES = [/gh[pousr]_[A-Za-z0-9]{16,}/, /sk-[A-Za-z0-9_-]{16,}/, /AKIA[0-9A-Z]{12,}/, /[A-Za-z0-9+/_-]{32,}={0,2}/]

export type Described = { text: string } | { error: string }

/** What a description and a rule have in common: one line, nothing hidden, at most `max` characters as the helper counts them. The problem in words, or undefined. */
export function lineProblem(what: string, text: string, max: number): string | undefined {
  if (/[\r\n]/.test(text)) return `${what} must be one line, without a newline.`
  // Invisible text could hide what a dialog or a judge is shown.
  if (hides(text)) return `${what} must not hold control, invisible or blank-looking characters (such as a zero-width mark or a no-break space).`
  const length = [...text].length
  return length > max ? `${what} is ${length} characters; the limit is ${max}.` : undefined
}

export function checkDescription(input: unknown): Described {
  if (typeof input !== 'string') return { error: 'description must be a string.' }
  const text = input.trim()
  if (text === '') return { error: 'description is required: say what the credential is for.' }
  const problem = lineProblem('description', text, DESCRIPTION_MAX)
  if (problem !== undefined) return { error: problem }
  if (SECRET_SHAPES.some(shape => shape.test(text))) {
    return { error: 'description looks like it contains a secret value. Describe what the credential is for and leave the value out.' }
  }
  return { text }
}
