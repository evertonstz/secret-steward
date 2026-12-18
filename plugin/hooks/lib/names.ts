/** A minted secret name: the base, `_`, six random characters (D9). The shape is what the hooks look for in a command. */
export const NAME_SHAPE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/g
/** Same shape without the `g` flag: a hook matcher must not carry `lastIndex` between calls. */
export const NAME_PROBE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/

const ALPHABET = 'abcdefghijklmnopqrstuvwxyz0123456789'
const BASE_SHAPE = /^[A-Z][A-Z0-9_]{1,40}$/
const NAME_WHOLE = /^[A-Z][A-Z0-9_]*_[a-z0-9]{6}$/
const MAX_ATTEMPTS = 20
// A suffix the caller may have typed in the shape of ours. It must hold a digit: without that rule
// the last word of `API_SECRET` would read as a suffix and be cut off.
const FAKE_SUFFIX = /_(?=[a-z0-9]*\d)[a-z0-9]{6}$/i

export type Minted = { name: string } | { error: string }

/** `BASE_xxxxxx` from a base: uppercased, a trailing suffix the caller added removed, the six characters random and unused. */
export function mintName(base: string, taken: ReadonlySet<string>, rand: () => number): Minted {
  const cleaned = base.trim().replace(FAKE_SUFFIX, '').toUpperCase()
  if (!BASE_SHAPE.test(cleaned)) {
    return { error: 'base_name must be 2 to 41 characters: capital letters, digits and underscores, starting with a letter (for example GITHUB_TOKEN).' }
  }
  for (let attempt = 0; attempt < MAX_ATTEMPTS; attempt++) {
    let suffix = ''
    for (let i = 0; i < 6; i++) suffix += ALPHABET[Math.min(ALPHABET.length - 1, Math.floor(rand() * ALPHABET.length))]
    const name = `${cleaned}_${suffix}`
    if (!taken.has(name)) return { name }
  }
  return { error: 'no unused name found; try again' }
}

/** Every secret-shaped name in `text`, once each, in order of first appearance. */
export function findNames(text: string): string[] {
  return [...new Set(text.match(NAME_SHAPE) ?? [])]
}

export const isName = (text: string): boolean => NAME_WHOLE.test(text)
