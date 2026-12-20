// Which local files a shell command runs or reads as code, so the rules judge can read them with the command.
// Pure and conservative: a path is returned only when it is fully known from the command's own text. Anything built at
// run time (an unknown variable, a glob, a backtick, a brace list) is skipped. Only source-like extensions are ever
// returned: never .env, .json, keys or a file with no extension. The shell reading lives in `shell.ts`; this file is the
// policy: which programs read or write which files, and what the judge is told about a file it is not shown.

import { absolute, basename, type Ctx, type Hooks, metaIncludes, normalise, scan, scanSub, U } from './shell.js'

export const FILE_MAX = 16000
export const FILES_MAX = 4
/** At most this many listed-but-not-shown entries go to the judge. */
export const NOT_SHOWN_MAX = 8
/** A command longer than this is not read at all: the reader is quadratic on hostile input (each `$` slices the rest of the text) and the model controls the length. */
export const COMMAND_MAX = 20000
/** A file over this many bytes is not read. */
export const FILE_BYTES_MAX = 1_000_000
/** How many levels of `eval '...'` and `bash -c '...'` inside each other are read: each one reads the rest of the text again. */
const CODE_DEPTH_MAX = 4

export const NOT_SHOWN = '[not shown]'
export const NOT_SHOWN_STALE = '[not shown: the command changes this file before using it; judge what the command writes to it]'

/** Stands for the files that the reader saw the command run or read as code without being able to tell which. It does not see every one: not a program with no source extension run by its path, nor what `xargs` or `find -exec` start. */
export const UNRESOLVED = 'a script this command runs (which file it is could not be read from the command)'

export type RuleFile = { path: string; text: string }
/**
 * One referenced path: `read` (one of the first four), `over` (past the cap) or `stale` (the command changes it first). At most one is
 * `unresolved`, and it comes first. `unnamed`: a program or script whose name has no source ending. It is never opened, because a key has
 * none either, and it is for the person and the agent only: the judge's entries stay the ones the benchmark measured.
 */
export type FilePlan = { path: string; use: 'read' | 'over' | 'stale' | 'unresolved' | 'unnamed' }[]

const EXT = /\.(sql|sh|bash|zsh|py|js|mjs|cjs|ts|mts|cts|rb|pl|jq)$/i
const INTERPRETER = /^(node|tsx|ts-node|bun|deno|python[0-9.]*|bash|sh|zsh|ruby|perl)$/
const SHELL = /^(bash|sh|zsh)$/
// Inline code or a module name instead of a script: `bash -c`, `python -m`, `node -e`, `perl -e`. `bash -e` is errexit, not code.
const INLINE_SHELL = /^-[a-zA-Z]*c$/
const INLINE_OTHER = /^(-[a-zA-Z]*[cemEp]|--eval|--print|--command)$/
// Programs whose -f / --file is not a script to run (a force flag, a follow flag, a tar or compose file).
const NOT_A_SCRIPT_FLAG = new Set(['rm', 'cp', 'mv', 'ln', 'tail', 'git', 'cut', 'tar', 'curl', 'docker', 'kubectl', 'grep'])
const GIT_REWRITES = new Set(['checkout', 'restore', 'pull', 'apply', 'stash', 'reset', 'merge', 'rebase', 'switch', 'cherry-pick', 'revert', 'am'])
const COPIES = new Set(['cp', 'gcp', 'mv', 'gmv', 'ln', 'install', 'rsync', 'ditto', 'scp'])
// Programs that change the files they are given.
const CHANGES = new Set(['tee', 'sponge', 'truncate', 'ed', 'ex'])

/** True when a path (a link's target, say) ends in a source extension the judge may read. */
export const isSourcePath = (path: string): boolean => EXT.test(path)

type Ref = { path: string; stale: boolean }
/** `unresolved`: the judge is told that something is missing. `unnamed`: the paths that are not opened, '' for one the command does not say. */
type Facts = { refs: Ref[]; writes: Set<string>; dirty: string[]; unresolved: boolean; unnamed: Set<string> }

// Folders of installed programs: those are no scripts of a project.
const INSTALLED = /^\/(?:bin|sbin|usr|opt\/homebrew|opt\/local|nix|System|Library|Applications)\//

/** A cut file ends with a line saying how many characters are not shown. */
export function cutFile(text: string): string {
  return text.length <= FILE_MAX ? text : `${text.slice(0, FILE_MAX)}\n[${text.length - FILE_MAX} characters not shown]`
}

const underAny = (p: string, dirs: Iterable<string>): boolean => {
  for (const d of dirs) if (p === d || p.startsWith(d === '/' ? '/' : `${d}/`)) return true
  return false
}

function policy(facts: Facts): Hooks {
  let depth = 0
  /** The path as far as the command says it, '' when a part is only known at run time. */
  const known = (word: string, ctx: Ctx): string => {
    const p = absolute(word, ctx) ?? word
    return p.includes(U) ? '' : p
  }
  /** Something that surely runs is not shown to the judge. */
  const missing = (path: string): void => {
    facts.unresolved = true
    facts.unnamed.add(path)
  }
  const read = (word: string | undefined, ctx: Ctx): void => {
    const p = absolute(word, ctx)
    if (p !== null && EXT.test(p)) facts.refs.push({ path: p, stale: underAny(p, facts.dirty) })
    // A source file for sure, but in a folder or under a name that only the run knows.
    else if (p === null && word !== undefined && EXT.test(word)) missing('')
  }
  const write = (word: string | undefined, ctx: Ctx): void => {
    const p = absolute(word, ctx)
    if (p !== null) facts.writes.add(p)
  }
  /** A file that surely runs: one the judge cannot be shown must at least be named as missing. */
  const script = (word: string, ctx: Ctx): void => {
    const p = absolute(word, ctx)
    if (p !== null && EXT.test(p)) return read(word, ctx)
    missing(known(word, ctx))
  }
  /** Code in a word: `bash -c '...'`, `eval '...'`. It is read like the command itself; a part that is only known at run time may be any command. */
  const code = (text: string, ctx: Ctx, inSubst: boolean): void => {
    if (depth >= CODE_DEPTH_MAX || new RegExp(`(?:^|[;&|\\n(])\\s*${U}`).test(text)) missing('')
    if (depth >= CODE_DEPTH_MAX) return
    depth++
    scanSub(text, ctx, inSubst)
    depth--
  }
  // Every file under a folder may be different from here on (git checkout, tar x, unzip, wget): later reads there are stale.
  const dirty = (dir: string | null | undefined): void => {
    if (dir !== null && dir !== undefined) facts.dirty.push(dir)
  }
  const valueOf = (args: readonly string[], ...flags: string[]): string | undefined => {
    for (const [i, a] of args.entries()) {
      if (flags.includes(a)) return args[i + 1]
      for (const f of flags) if (f.startsWith('--') && a.startsWith(`${f}=`)) return a.slice(f.length + 1)
    }
    return undefined
  }

  const interpreter = (prog: string, args: readonly string[], ctx: Ctx, inSubst: boolean): void => {
    const isShell = SHELL.test(prog)
    const inline = isShell ? INLINE_SHELL : INLINE_OTHER
    const manages = prog === 'deno' || prog === 'bun'
    const rest = manages && args[0] === 'run' ? args.slice(1) : args
    for (const [i, w] of rest.entries()) {
      if (!w.startsWith('-')) {
        // `bun install`, `deno task x`: a word of its own, not a file.
        if (manages && !w.includes('/') && !EXT.test(w)) return
        script(w, ctx)
        // After a flag this may have been the flag's value (`node -r ./a.js x.js`), and the next word the script.
        const next = rest[i + 1]
        if (i > 0 && next !== undefined && EXT.test(next)) read(next, ctx)
        return
      }
      if (!inline.test(w)) continue
      const text = rest[i + 1]
      if (!isShell || text === undefined) return
      // A new shell: a variable that is not exported is not known there.
      const vars = ctx.vars
      ctx.vars = new Map()
      code(text, ctx, inSubst)
      ctx.vars = vars
      return
    }
  }

  const evaluate = (text: string, ctx: Ctx, inSubst: boolean): void => {
    code(text, ctx, inSubst)
    // It runs in this shell, so a folder or a variable it sets holds afterwards.
    if (/\b(?:cd|pushd|popd)\b/.test(text)) ctx.cwd = null
    if (text.includes('=')) ctx.vars.clear()
  }

  const gitDirty = (args: readonly string[], ctx: Ctx): void => {
    let dir: string | null = ctx.cwd
    for (let k = 0; k < args.length; k++) {
      const a = args[k]!
      if (a === '-C') dir = absolute(args[++k], ctx)
      else if (a === '-c') k++
      else if (!a.startsWith('-')) return GIT_REWRITES.has(a) ? dirty(dir) : undefined
    }
  }

  /** Programs that change files: what is on disk now is not what the command will use. */
  const writers = (prog: string, args: readonly string[], plain: readonly string[], ctx: Ctx): void => {
    const target = valueOf(args, '-t', '--target-directory')
    if (CHANGES.has(prog)) for (const a of plain) write(a, ctx)
    else if (COPIES.has(prog)) write(target ?? plain.at(-1), ctx)
    else if (prog === 'openssl') write(valueOf(args, '-out'), ctx)
    else if (prog === 'patch') write(plain[0], ctx)
    else if (prog === 'sed' || prog === 'gsed' || prog === 'perl') {
      if (args.some(a => /^-[a-zA-Z]*i/.test(a) || (prog !== 'perl' && /^--in-place(=|$)/.test(a)))) for (const a of plain) write(a, ctx)
    } else if (prog === 'wget') {
      const o = valueOf(args, '-O', '--output-document')
      if (o !== undefined) write(o, ctx)
      else dirty(absolute(valueOf(args, '-P', '--directory-prefix') ?? '.', ctx))
    } else if (prog === 'curl' && args.some(a => /^-[a-zA-Z]*O$/.test(a) || a === '--remote-name')) {
      for (const a of plain) if (a.includes('://') && !a.includes(U)) write(`${ctx.cwd ?? U}/${basename(a.split(/[?#]/)[0]!)}`, ctx)
    } else if (prog === 'git') gitDirty(args, ctx)
    else if (prog === 'tar' && (/^-?[a-zA-Z]*x/.test(args[0] ?? '') || args.some(a => a === '--extract' || a === '--get'))) dirty(absolute(valueOf(args, '-C', '--directory') ?? '.', ctx))
    else if (prog === 'unzip') dirty(absolute(valueOf(args, '-d') ?? '.', ctx))
    else if (/^(gunzip|bunzip2|unxz)$/.test(prog) || ((prog === 'gzip' || prog === 'xz') && args.some(a => /^-[a-zA-Z]*d/.test(a) || a === '--decompress'))) {
      for (const a of plain) write(a.replace(/\.(gz|bz2|xz|z)$/i, ''), ctx)
    }
  }

  const command = (words: readonly string[], ctx: Ctx, pipes: boolean, inSubst: boolean): void => {
    const name = words[0]!
    // `tsx@4.19.2` is `tsx`.
    const prog = basename(name).replace(/@[^/]*$/, '')
    const args = words.slice(1)
    const plain = args.filter(a => !a.startsWith('-'))
    // Flags that name a file whatever the program: psql -f, curl -o, jq -f, dd of=.
    for (const [i, w] of words.entries()) {
      const next = words[i + 1]
      if (!NOT_A_SCRIPT_FLAG.has(prog)) {
        if (w === '-f' || w === '--file') read(next, ctx)
        else if (w.startsWith('--file=')) read(w.slice(7), ctx)
        else if (/^-f[^-]/.test(w)) read(w.slice(2), ctx)
      }
      if (w === '-o' || w === '--output') write(next, ctx)
      else if (w.startsWith('--output=')) write(w.slice(9), ctx)
      if (/\\ir?[ \t]/.test(w)) metaIncludes(w, ctx)
      if (w.startsWith('of=') && prog === 'dd') write(w.slice(3), ctx)
    }
    writers(prog, args, plain, ctx)
    if (prog === 'source' || prog === '.') {
      if (args[0] !== undefined) script(args[0], ctx)
    } else if (prog === 'eval') evaluate(args.join(' '), ctx, inSubst)
    else if (INTERPRETER.test(prog)) interpreter(prog, args, ctx, inSubst)
    else if (prog === 'cat' && (pipes || inSubst)) for (const a of plain) read(a, ctx)
    // A program run by path: ./run.sh, scripts/run.sh. A bare name comes from PATH and is not a file here.
    if (name.includes('/') && EXT.test(name)) read(name, ctx)
    else if (name.includes('/') || name.includes(U)) {
      const p = known(name, ctx)
      if (!INSTALLED.test(p)) facts.unnamed.add(p)
    }
  }
  return { read, write, command }
}

/**
 * Every source file `command` runs or reads as code, in the order the command uses them, deduplicated: the first
 * `FILES_MAX` are `read`, the rest `over`, and one the command itself changes first is `stale` (what is on disk is not
 * what runs). Never throws. A script it cannot name, a command over `COMMAND_MAX` characters and a reader that gives up
 * add one `unresolved` entry: the judge must know that something was not shown.
 */
export function planFiles(command: string, cwd: string, home: string): FilePlan {
  const unknown: FilePlan = [{ path: UNRESOLVED, use: 'unresolved' }]
  if (command.length > COMMAND_MAX) return unknown
  try {
    const facts: Facts = { refs: [], writes: new Set(), dirty: [], unresolved: false, unnamed: new Set() }
    const ctx: Ctx = { home, vars: new Map(), cwd: cwd.startsWith('/') ? normalise(cwd) : null, frames: [], orSpan: null, hooks: policy(facts) }
    scan(command, ctx, false)
    const stale = new Map<string, boolean>()
    for (const r of facts.refs) stale.set(r.path, (stale.get(r.path) ?? false) || r.stale || underAny(r.path, facts.writes))
    let shown = 0
    const found: FilePlan = [...stale].map(([path, isStale]) => ({ path, use: isStale ? 'stale' : shown++ < FILES_MAX ? 'read' : 'over' }))
    return [...(facts.unresolved ? unknown : []), ...found, ...[...facts.unnamed].map(path => ({ path, use: 'unnamed' as const }))]
  } catch {
    return unknown
  }
}

/** The paths of a plan to read. */
export const referencedFiles = (command: string, cwd: string, home: string): string[] =>
  planFiles(command, cwd, home).flatMap(e => (e.use === 'read' ? [e.path] : []))

/**
 * What the judge is given: each `read` path with its text when there is one, and every other referenced path (past the
 * cap, stale, unresolved, or with no text) as an entry that says it was not shown, at most `NOT_SHOWN_MAX` of those. `texts` are the
 * texts as they are to be sent (already masked and cut).
 */
export function assembleFiles(plan: FilePlan, texts: ReadonlyMap<string, string>): RuleFile[] {
  const out: RuleFile[] = []
  let hidden = 0
  for (const { path, use } of plan) {
    if (use === 'unnamed') continue
    const text = use === 'read' ? texts.get(path) : undefined
    if (text !== undefined) out.push({ path, text })
    else if (hidden < NOT_SHOWN_MAX) {
      hidden++
      out.push({ path, text: use === 'stale' ? NOT_SHOWN_STALE : NOT_SHOWN })
    }
  }
  return out
}

/** The files of `available` that `command` references, as the plugin would send them (cut), with `[not shown]` for the rest: one place for the plugin's choice and the benchmark's. */
export function selectFiles(command: string, cwd: string, home: string, available: readonly RuleFile[]): RuleFile[] {
  return assembleFiles(planFiles(command, cwd, home), new Map(available.map(f => [f.path, cutFile(f.text)])))
}

/** A script of the command that no check read: its name, and why, for the box and for the agent. */
export type Unread = { name: string; why: string }

const UNREAD_WHY = {
  unnamed: 'its name has no ending such as .sh',
  stale: 'the command changes it first',
  over: `only the first ${FILES_MAX} scripts are read`,
  read: 'it is missing or too large, or a secret is locked',
} as const

const UNREAD_MAX = 8
// The box and the agent's note speak as the plugin, and a hostile repository can choose a file's name: no name may hold a sentence.
const PLAIN_NAME = /^[\w.@+-]{1,60}$/

/** What of `plan` was not read, at most `UNREAD_MAX` and a count of the rest. The `unresolved` entry is skipped when there are `unnamed` ones: they list the same scripts. */
export function unreadOf(plan: FilePlan, texts: ReadonlyMap<string, string>): Unread[] {
  const isListed = plan.some(e => e.use === 'unnamed')
  const all = plan.flatMap(({ path, use }): Unread[] => {
    if (use === 'unresolved' ? isListed : texts.has(path)) return []
    if (use === 'unresolved' || path === '') return [{ name: 'a script', why: 'the command does not say plainly which file it is' }]
    const name = basename(path)
    return [{ name: PLAIN_NAME.test(name) ? name : 'a script with an unusual name', why: UNREAD_WHY[use] }]
  })
  return all.length <= UNREAD_MAX ? all : [...all.slice(0, UNREAD_MAX), { name: `${all.length - UNREAD_MAX} more`, why: 'not listed here' }]
}
