// A path as `/secret` prints it: a character that is invisible, looks like a space or reorders the line is shown by its number.
// A letter that only looks like another one (a Cyrillic `\u0435` for an `e`) is drawn as it is. Pure: no `$`.

// Control, format and tag characters, lone halves of a pair, line separators, every space but the plain one, and the fillers and
// marks that draw nothing (U+3164, U+115F, U+1160, U+FFA0, variation selectors) or an empty cell (U+2800, U+16FE4, U+1D159).
// The helper has the same list: `is_hidden` in crates/steward-core/src/request.rs.
const HIDING = /(?! )[\p{Cc}\p{Cf}\p{Cs}\p{Z}\p{Default_Ignorable_Code_Point}\u2800\u{16fe4}\u{1d159}]/gu
// The blocks whose letters a terminal draws from right to left: it reorders the line around them.
const RIGHT_TO_LEFT = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc\u{10800}-\u{10fff}\u{1e800}-\u{1efff}]/gu

const byNumber = (ch: string): string => `\\u{${ch.codePointAt(0)!.toString(16)}}`

/** A folder or a program, safe to print. */
export const visiblePath = (path: string): string => path.replace(HIDING, byNumber).replace(RIGHT_TO_LEFT, byNumber)
