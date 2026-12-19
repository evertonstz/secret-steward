// What a dialog draws must be what is there: a character that is invisible, looks like a space or reorders the line is shown by
// its number. A letter that only looks like another one (a Cyrillic `\u0435` for an `e`) is drawn as it is. Pure: no `$`.

// Control, format and tag characters, lone halves of a pair, line separators, every space but the plain one, and the fillers and
// marks that draw nothing (U+3164, U+115F, U+1160, U+FFA0, variation selectors) or an empty cell (U+2800, U+16FE4, U+1D159).
// The helper has the same list: `is_hidden` in crates/steward-core/src/request.rs.
const HIDING = /(?! )[\p{Cc}\p{Cf}\p{Cs}\p{Z}\p{Default_Ignorable_Code_Point}\u2800\u{16fe4}\u{1d159}]/u
const HIDING_ALL = new RegExp(HIDING.source, 'gu')
// The blocks whose letters a terminal draws from right to left.
const RIGHT_TO_LEFT = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc\u{10800}-\u{10fff}\u{1e800}-\u{1efff}]/gu

const byNumber = (ch: string): string => `\\u{${ch.codePointAt(0)!.toString(16)}}`

/** True when the text holds a character that a person would not see, or would take for a plain space. */
export const hides = (text: string): boolean => HIDING.test(text)

/**
 * The text as a dialog may draw it. `words` (a rule, a description): one line, a line break or a tab is a space. `path` (a folder, a
 * program): also a right-to-left letter by its number, because a terminal reorders the line around it. `command`: as `path`, with its
 * line breaks and tabs kept. Mask values before this: a value that holds such a character no longer matches after it.
 */
export function visible(text: string, kind: 'words' | 'path' | 'command' = 'words'): string {
  if (kind === 'words') return text.replace(/[\t\n\r\v\f]/g, ' ').replace(HIDING_ALL, byNumber)
  return text.replace(HIDING_ALL, ch => (kind === 'command' && (ch === '\n' || ch === '\t') ? ch : byNumber(ch))).replace(RIGHT_TO_LEFT, byNumber)
}

/** A command in a block of its own: every line starts with `| `, because a command is untrusted text and could imitate the plugin's own rows. */
export const asBlock = (command: string): string =>
  command
    .split('\n')
    .map(l => `| ${l}`)
    .join('\n')
