// A small shell reader for `files.ts`: it walks a command's text, keeps the state that decides which file a relative path
// means (the cwd and literal variables), and hands each simple command to a policy. Not a full parser: it knows quotes, `$`,
// heredocs, redirections, separators, subshells, function bodies and the control keywords. Pure, no `$`.
//
// A `cd` or an assignment is trusted afterwards only when it surely ran in this shell: first in its statement, or later in an
// `&&` chain for the rest of that chain. After a list ends, what a `&&`/`||` branch, a loop, an `if`/`case` body changed is
// unknown. A command in a pipeline or before a single `&` runs in a subshell and changes nothing.

/** Stands for a part of a word that cannot be known before the command runs. */
export const U = '\u0000'

/** What a body (a loop, an `if`, a `case`, the commands after `&&` or `||`) may have changed. */
type Frame = { cd: boolean; vars: Set<string> }

/** The policy a reader calls: which programs read or write which files. */
export type Hooks = {
  /** A simple command with its keywords, assignments and wrappers already removed (never empty). */
  command: (words: readonly string[], ctx: Ctx, pipes: boolean, inSubst: boolean) => void
  /** A file read as code (`< X`, a `\i X` line). */
  read: (word: string | undefined, ctx: Ctx) => void
  /** A file the command writes (`> X`). */
  write: (word: string | undefined, ctx: Ctx) => void
}

export type Ctx = {
  home: string
  vars: Map<string, string>
  cwd: string | null
  frames: Frame[]
  orSpan: Frame | null
  hooks: Hooks
}

type Saved = { cwd: string | null; vars: Map<string, string>; frames: Frame[]; orSpan: Frame | null }
type Sep = ';' | '&&' | '||' | '|' | '&'

export const basename = (p: string): string => p.slice(p.lastIndexOf('/') + 1)
const isDigits = (s: string): boolean => /^[0-9]+$/.test(s)
const isAssign = (w: string): boolean => /^[A-Za-z_][A-Za-z0-9_]*=/.test(w)

export function normalise(path: string): string {
  const out: string[] = []
  for (const part of path.split('/')) {
    if (part === '' || part === '.') continue
    if (part === '..') out.pop()
    else out.push(part)
  }
  return `/${out.join('/')}`
}

/** The absolute path of a resolved word, or null when part of it is unknown. */
export function absolute(word: string | undefined, ctx: Ctx): string | null {
  if (word === undefined || word === '' || word.includes(U)) return null
  if (word.startsWith('/')) return normalise(word)
  return ctx.cwd === null ? null : normalise(`${ctx.cwd}/${word}`)
}

// A subshell keeps its own cwd and variables: what it changes is undone when it ends. Reads and writes found inside still count.
function save(ctx: Ctx): Saved {
  const saved = { cwd: ctx.cwd, vars: new Map(ctx.vars), frames: ctx.frames, orSpan: ctx.orSpan }
  ctx.frames = []
  ctx.orSpan = null
  return saved
}
function restore(ctx: Ctx, saved: Saved): void {
  ctx.cwd = saved.cwd
  ctx.vars = saved.vars
  ctx.frames = saved.frames
  ctx.orSpan = saved.orSpan
}
export function scanSub(src: string, ctx: Ctx, inSubst: boolean): void {
  const saved = save(ctx)
  try {
    scan(src, ctx, inSubst)
  } finally {
    restore(ctx, saved)
  }
}

/** A body that ends: a cwd or variable it set may not hold afterwards. */
function endBody(ctx: Ctx, frame: Frame): void {
  if (frame.cd) ctx.cwd = null
  for (const v of frame.vars) ctx.vars.delete(v)
}
const noteCd = (ctx: Ctx): void => {
  for (const f of [ctx.frames.at(-1), ctx.orSpan]) if (f) f.cd = true
}
const noteVar = (ctx: Ctx, name: string): void => {
  for (const f of [ctx.frames.at(-1), ctx.orSpan]) if (f) f.vars.add(name)
}
const forget = (ctx: Ctx, name: string): void => {
  ctx.vars.delete(name)
  noteVar(ctx, name)
}

/** The index of the quote that closes the one at `open`; -1 when there is none. `escapes`: the quote of `$'...'`, where a backslash hides the next character. */
function closeQuote(src: string, open: number, escapes: boolean): number {
  if (!escapes) return src.indexOf("'", open + 1)
  for (let k = open + 1; k < src.length; k++) {
    if (src[k] === '\\') k++
    else if (src[k] === "'") return k
  }
  return -1
}

/** The index of the last character of the quoted part or the escape that starts at `k`; `k` itself when none does, -1 when a quote never closes. */
function endOfQuoted(src: string, k: number): number {
  const c = src[k]
  if (c === '\\') return k + 1
  if (c === "'") return closeQuote(src, k, false)
  if (c === '$' && src[k + 1] === "'") return closeQuote(src, k + 1, true)
  if (c !== '"') return k
  for (k++; k < src.length && src[k] !== '"'; k++) if (src[k] === '\\') k++
  return k
}

/** The index of the character that closes the group opened at `open`, skipping quotes; -1 when there is none. `counts`: whether a bracket at an index is one. */
function closeGroup(src: string, open: number, [opens, closes]: readonly [string, string], counts: (k: number) => boolean): number {
  let depth = 1
  for (let k = open + 1; k < src.length; k++) {
    const end = endOfQuoted(src, k)
    if (end === -1) return -1
    if (end !== k) k = end
    else if (src[k] === opens && counts(k)) depth++
    else if (src[k] === closes && counts(k) && --depth === 0) return k
  }
  return -1
}

const closeParen = (src: string, open: number): number => closeGroup(src, open, ['(', ')'], () => true)

/** A `{` or `}` counts only as a word of its own. */
const closeBrace = (src: string, open: number): number =>
  closeGroup(src, open, ['{', '}'], k => (k === 0 || /[\s;&|()]/.test(src[k - 1]!)) && (k + 1 >= src.length || /[\s;&|()]/.test(src[k + 1]!)))

/** `$NAME`, `${NAME}`, `$(...)` at `k`: the text it stands for (U when unknown) and the index after it. A `$(...)` is also scanned as a command. `inQuotes`: inside double quotes, where `$'` starts nothing. */
function dollar(src: string, k: number, ctx: Ctx, inQuotes: boolean): { text: string; next: number } {
  const rest = src.slice(k + 1)
  if (rest.startsWith('(')) {
    const close = closeParen(src, k + 1)
    const end = close === -1 ? src.length : close
    if (!rest.startsWith('((')) scanSub(src.slice(k + 2, end), ctx, true)
    return { text: U, next: end + 1 }
  }
  const known = (name: string): string => ctx.vars.get(name) ?? (name === 'HOME' && ctx.home !== '' ? ctx.home : U)
  if (rest.startsWith('{')) {
    const close = src.indexOf('}', k)
    const end = close === -1 ? src.length : close
    const name = src.slice(k + 2, end)
    return { text: /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) ? known(name) : U, next: end + 1 }
  }
  if (rest.startsWith("'") && !inQuotes) {
    const close = closeQuote(src, k + 1, true)
    return { text: U, next: close === -1 ? src.length : close + 1 }
  }
  const m = /^[A-Za-z_][A-Za-z0-9_]*/.exec(rest)
  if (m !== null) return { text: known(m[0]), next: k + 1 + m[0].length }
  // `$1`, `$@`, `$?` and the like; before anything else a `$` is only a `$`.
  return /^[0-9@*#?$!-]/.test(rest) ? { text: U, next: k + 2 } : { text: '$', next: k + 1 }
}

const unquote = (path: string): string => path.replace(/^['"]|['"]$/g, '')

/** The files named by `\i` and `\ir` lines of psql input (a `-c` argument). */
export function metaIncludes(text: string, ctx: Ctx): void {
  for (const m of text.matchAll(/(?:^|\n|;)[ \t]*\\ir?[ \t]+(\S+)/g)) ctx.hooks.read(unquote(m[1]!), ctx)
}

/** A heredoc body is data. Only `\i` lines count, and in an unquoted body the `$(...)` it expands. */
function heredocBody(body: string, quoted: boolean, ctx: Ctx): void {
  for (const line of body.split('\n')) {
    const m = /^[ \t]*\\ir?[ \t]+(\S+)/.exec(line)
    if (m !== null && !/[$`]/.test(m[1]!)) ctx.hooks.read(unquote(m[1]!), ctx)
  }
  if (quoted) return
  for (let k = body.indexOf('$('); k !== -1; k = body.indexOf('$(', k + 2)) {
    const close = closeParen(body, k + 1)
    scanSub(body.slice(k + 2, close === -1 ? body.length : close), ctx, true)
    if (close === -1) break
  }
}

function setVars(words: readonly string[], ctx: Ctx): void {
  for (const w of words) {
    const m = /^([A-Za-z_][A-Za-z0-9_]*)=([\s\S]*)$/.exec(w)
    if (m === null) continue
    noteVar(ctx, m[1]!)
    if (m[2]!.includes(U)) ctx.vars.delete(m[1]!)
    else ctx.vars.set(m[1]!, m[2]!)
  }
}

/** Control words in command position open and close bodies, or are only keywords before the command. Returns the rest, or undefined when nothing is left to run. */
function control(all: readonly string[], ctx: Ctx): readonly string[] | undefined {
  let words = all
  while (words.length > 0) {
    const w = words[0]!
    if (w === 'if' || w === 'while' || w === 'until' || w === 'case') ctx.frames.push({ cd: false, vars: new Set() })
    else if (w === 'for' || w === 'select') {
      ctx.frames.push({ cd: false, vars: new Set() })
      if (words[1] !== undefined) forget(ctx, words[1])
      return undefined
    } else if (w === 'elif' || w === 'else') {
      // The earlier branch may or may not have run: what it changed is unknown here.
      const f = ctx.frames.at(-1)
      if (f !== undefined) endBody(ctx, f)
    } else if (w === 'fi' || w === 'done' || w === 'esac') {
      const f = ctx.frames.pop()
      if (f !== undefined) endBody(ctx, f)
    } else if (w !== 'then' && w !== 'do' && w !== '!' && w !== '{' && w !== '}') break
    words = words.slice(1)
  }
  return words.length > 0 ? words : undefined
}

const WRAPPERS = new Set(['env', 'time', 'nohup', 'exec', 'command', 'sudo'])

/** Drops leading flags; those in `valued` take the next word with them. */
function skipFlags(words: readonly string[], valued: readonly string[] = []): readonly string[] {
  let k = 0
  while (k < words.length && words[k]!.startsWith('-')) {
    if (words[k] === '--') return words.slice(k + 1)
    k += valued.includes(words[k]!) ? 2 : 1
  }
  return words.slice(k)
}

/** The command a wrapper runs: env, time, sudo, timeout, nice, npx, bunx, pnpm/yarn exec or dlx, uv run, and leading assignments. */
function unwrap(all: readonly string[]): { words: readonly string[]; wrapped: boolean } {
  let words = all
  let wrapped = false
  while (words.length > 0) {
    const first = words[0]!
    const base = basename(first)
    const next = words[1] ?? ''
    if (isAssign(first)) words = words.slice(1)
    else if (WRAPPERS.has(base)) {
      wrapped = true
      words = skipFlags(words.slice(1), ['-u', '--unset', '--user', '-g', '--group', '-C', '--chdir', '-a'])
    } else if (base === 'timeout') {
      wrapped = true
      const rest = skipFlags(words.slice(1), ['-k', '-s', '--kill-after', '--signal'])
      words = /^[0-9.]+[smhd]?$/.test(rest[0] ?? '') ? rest.slice(1) : rest
    } else if (base === 'nice') {
      wrapped = true
      words = skipFlags(words.slice(1), ['-n', '--adjustment'])
    } else if (base === 'npx' || base === 'bunx') {
      wrapped = true
      words = skipFlags(words.slice(1), ['-p', '--package'])
    } else if ((base === 'pnpm' || base === 'yarn' || base === 'npm') && (next === 'exec' || next === 'dlx')) {
      wrapped = true
      words = skipFlags(words.slice(2))
    } else if (base === 'uv' && next === 'run') {
      wrapped = true
      words = skipFlags(words.slice(2), ['--with', '-p', '--python'])
    } else break
  }
  return { words, wrapped }
}

/** One simple command in order, so a `cd` and an assignment hold for what follows. `noEffect`: it runs in a subshell (a pipeline, before `&`). */
function step(all: readonly string[], pipes: boolean, ctx: Ctx, inSubst: boolean, noEffect: boolean): void {
  const kept = control(all, ctx)
  if (kept === undefined) return
  const { words, wrapped } = unwrap(kept)
  if (words.length === 0) {
    if (!wrapped && !noEffect) setVars(kept, ctx)
    return
  }
  const base = basename(words[0]!)
  const args = words.slice(1)
  const plain = args.filter(a => !a.startsWith('-'))
  if (/^(export|declare|local|readonly|typeset)$/.test(base)) {
    if (!noEffect) setVars(args, ctx)
  } else if (base === 'cd' || base === 'pushd') {
    if (noEffect) return
    // `cd old new` (zsh) goes to a folder the text does not name, and bash refuses it.
    ctx.cwd = args.length === 0 ? ctx.home || null : args[0] === '-' || plain.length !== 1 ? null : absolute(plain[0], ctx)
    noteCd(ctx)
  } else if (base === 'popd') {
    if (!noEffect) ctx.cwd = null
  } else if (base === 'read') {
    for (const a of plain) forget(ctx, a)
  } else ctx.hooks.command(words, ctx, pipes, inSubst)
}

const FN_KEYWORD = /function[ \t]+[A-Za-z_][\w.:-]*[ \t]*(?:\([ \t]*\))?[ \t\n]*\{(?=[ \t\n])/y
const FN_PARENS = /[A-Za-z_][\w.:-]*[ \t]*\([ \t]*\)[ \t\n]*\{(?=[ \t\n])/y

/** Reads `src` as shell text, calling the policy for each simple command. */
export function scan(src: string, ctx: Ctx, inSubst: boolean): void {
  let i = 0
  let cur = ''
  let inWord = false
  let words: string[] = []
  let redir: '' | 'r' | 'w' | 'skip' = ''
  let prevPipe = false
  const heredocs: { delim: string; quoted: boolean; strip: boolean }[] = []
  const subshells: Saved[] = []

  const endWord = (): void => {
    if (!inWord) return
    const w = cur
    cur = ''
    inWord = false
    if (redir === 'r') ctx.hooks.read(w, ctx)
    else if (redir === 'w') ctx.hooks.write(w, ctx)
    else if (redir === '') words.push(w)
    redir = ''
  }
  const endCommand = (sep: Sep): void => {
    endWord()
    redir = ''
    const done = words
    words = []
    const noEffect = prevPipe || sep === '|' || sep === '&'
    prevPipe = sep === '|'
    if (done.length > 0) step(done, sep === '|', ctx, inSubst, noEffect)
    // What follows `&&` or `||` may not run: a cd or assignment there is unknown once the list ends.
    if ((sep === '&&' || sep === '||') && ctx.orSpan === null) ctx.orSpan = { cd: false, vars: new Set() }
  }
  const endList = (sep: Sep = ';'): void => {
    endCommand(sep)
    if (ctx.orSpan !== null) {
      endBody(ctx, ctx.orSpan)
      ctx.orSpan = null
    }
  }
  // The number before a redirection (`2>`) is a file descriptor, not an argument.
  const dropFd = (): void => {
    if (inWord && isDigits(cur)) {
      cur = ''
      inWord = false
    } else endWord()
  }

  while (i < src.length) {
    const c = src[i]!
    // A function definition: its body has its own state, restored afterwards. Reads and writes inside still count.
    if (!inWord && words.length === 0 && redir === '' && /[A-Za-z]/.test(c)) {
      let m: RegExpExecArray | null = null
      if (src.startsWith('function', i)) {
        FN_KEYWORD.lastIndex = i
        m = FN_KEYWORD.exec(src)
      }
      if (m === null) {
        FN_PARENS.lastIndex = i
        m = FN_PARENS.exec(src)
      }
      if (m !== null) {
        const open = i + m[0].length - 1
        const close = closeBrace(src, open)
        scanSub(src.slice(open + 1, close === -1 ? src.length : close), ctx, inSubst)
        i = close === -1 ? src.length : close + 1
        continue
      }
    }
    if (c === ' ' || c === '\t') {
      endWord()
      i++
    } else if (c === '\n') {
      endList()
      i++
      for (const h of heredocs.splice(0)) {
        const body: string[] = []
        while (i <= src.length) {
          const end = src.indexOf('\n', i)
          const line = src.slice(i, end === -1 ? src.length : end)
          i = end === -1 ? src.length + 1 : end + 1
          if ((h.strip ? line.replace(/^\t+/, '') : line) === h.delim) break
          body.push(line)
          if (end === -1) break
        }
        heredocBody(body.join('\n'), h.quoted, ctx)
      }
    } else if (c === ';') {
      endList()
      i++
    } else if (c === '&') {
      if (src[i + 1] === '>') {
        endWord()
        redir = 'w'
        i += src[i + 2] === '>' ? 3 : 2
      } else if (src[i + 1] === '&') {
        endCommand('&&')
        i += 2
      } else {
        // A command before a single `&` runs in the background, in a subshell; a new statement starts.
        endList('&')
        i++
      }
    } else if (c === '|') {
      const logical = src[i + 1] === '|'
      endCommand(logical ? '||' : '|')
      i += logical || src[i + 1] === '&' ? 2 : 1
    } else if (c === '(') {
      endCommand(';')
      subshells.push(save(ctx))
      i++
    } else if (c === ')') {
      endList()
      const saved = subshells.pop()
      if (saved !== undefined) restore(ctx, saved)
      i++
    } else if (c === '>') {
      dropFd()
      if (src[i + 1] === '&') {
        redir = 'skip'
        i += 2
      } else {
        redir = 'w'
        i += src[i + 1] === '>' || src[i + 1] === '|' ? 2 : 1
      }
    } else if (c === '<') {
      if (src.startsWith('<<<', i)) {
        dropFd()
        redir = 'skip'
        i += 3
      } else if (src.startsWith('<<', i)) {
        dropFd()
        i += 2
        const strip = src[i] === '-'
        if (strip) i++
        while (src[i] === ' ' || src[i] === '\t') i++
        let raw: string
        if (src[i] === "'" || src[i] === '"') {
          const close = src.indexOf(src[i]!, i + 1)
          raw = src.slice(i, close === -1 ? src.length : close + 1)
          i = close === -1 ? src.length : close + 1
        } else {
          const m = /^[^\s;&|<>()]*/.exec(src.slice(i))!
          raw = m[0]
          i += raw.length
        }
        heredocs.push({ delim: raw.replace(/[\\'"]/g, ''), quoted: /[\\'"]/.test(raw), strip })
      } else if (src[i + 1] === '(') {
        const close = closeParen(src, i + 1)
        const end = close === -1 ? src.length : close
        scanSub(src.slice(i + 2, end), ctx, false)
        cur += U
        inWord = true
        i = end + 1
      } else {
        dropFd()
        redir = 'r'
        i++
      }
    } else if (c === '#' && !inWord) {
      while (i < src.length && src[i] !== '\n') i++
    } else if (c === "'") {
      const close = src.indexOf("'", i + 1)
      cur += src.slice(i + 1, close === -1 ? src.length : close)
      inWord = true
      i = close === -1 ? src.length : close + 1
    } else if (c === '"') {
      inWord = true
      let k = i + 1
      while (k < src.length && src[k] !== '"') {
        const d = src[k]!
        if (d === '\\' && k + 1 < src.length) {
          const e = src[k + 1]!
          cur += '$`"\\'.includes(e) ? e : e === '\n' ? '' : `\\${e}`
          k += 2
        } else if (d === '$') {
          const r = dollar(src, k, ctx, true)
          cur += r.text
          k = r.next
        } else if (d === '`') {
          const close = src.indexOf('`', k + 1)
          const end = close === -1 ? src.length : close
          scanSub(src.slice(k + 1, end), ctx, true)
          cur += U
          k = end + 1
        } else {
          cur += d
          k++
        }
      }
      i = k + 1
    } else if (c === '\\') {
      if (src[i + 1] !== '\n') cur += src[i + 1] ?? ''
      inWord = true
      i += 2
    } else if (c === '$') {
      inWord = true
      const r = dollar(src, i, ctx, false)
      cur += r.text
      i = r.next
    } else if (c === '`') {
      inWord = true
      const close = src.indexOf('`', i + 1)
      const end = close === -1 ? src.length : close
      scanSub(src.slice(i + 1, end), ctx, true)
      cur += U
      i = end + 1
    } else if (c === '~' && !inWord && (i + 1 >= src.length || /[/\s;&|<>()]/.test(src[i + 1]!))) {
      cur += ctx.home !== '' ? ctx.home : U
      inWord = true
      i++
    } else {
      // A lone `{` is the group keyword; a `{` inside a word is a brace list.
      const group = c === '{' && !inWord && (i + 1 >= src.length || /\s/.test(src[i + 1]!))
      inWord = true
      cur += c === '*' || c === '?' || c === '[' || (c === '{' && !group) ? U : c
      i++
    }
  }
  endList()
  for (let saved = subshells.pop(); saved !== undefined; saved = subshells.pop()) restore(ctx, saved)
}
