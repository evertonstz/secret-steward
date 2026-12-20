/** A secret name, as the helper makes it: the base, `_`, six random characters (D9). The shape is what the hooks look for in a command. */
export const NAME_SHAPE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/g
/** Same shape without the `g` flag: a hook matcher must not carry `lastIndex` between calls. */
export const NAME_PROBE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/

const NAME_WHOLE = /^[A-Z][A-Z0-9_]*_[a-z0-9]{6}$/

/** Every secret-shaped name in `text`, once each, in order of first appearance. */
export function findNames(text: string): string[] {
  return [...new Set(text.match(NAME_SHAPE) ?? [])]
}

export const isName = (text: string): boolean => NAME_WHOLE.test(text)
