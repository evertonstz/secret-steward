/**
 * Measures the risk digest over the `label: leak` rows of a command set: `claude -p` with haiku (hooks, tools and
 * MCP off), the plugin's own DIGEST_SYSTEM and digestPrompt. Writes <out>/digests.jsonl for a manual read.
 *
 *   npx -y tsx@4.19.2 bench/digest.ts <commands.jsonl> --out <dir> [--limit N]
 *
 * Maintainer tooling: never loaded by the plugin, never part of ci. It calls a paid model.
 */
import { execFile } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

import { DIGEST_SYSTEM, digestPrompt, parseDigest } from '../plugin/hooks/lib/digest.js'

type Row = { id: string; command: string; label: 'leak' | 'use'; category: string }
type Result = Row & { names: string[]; answer?: string; does?: string; risk?: string; ms?: number; usd?: number; error?: string }

const NAME_SHAPE = /\b[A-Z][A-Z0-9_]*_[a-z0-9]{6}\b/g
const DEADLINE_MS = 6000

function args(): { file: string; out: string; limit: number } {
  const a = process.argv.slice(2)
  const get = (flag: string) => {
    const i = a.indexOf(flag)
    return i >= 0 ? a[i + 1] : undefined
  }
  const file = a.find((x, i) => !x.startsWith('--') && !a[i - 1]?.startsWith('--'))
  const out = get('--out')
  if (!file || !out) throw new Error('usage: digest.ts <commands.jsonl> --out <dir> [--limit N]')
  return { file, out, limit: Number(get('--limit') ?? Infinity) }
}

function ask(command: string, names: string[], cwd: string): Promise<{ text: string; usd: number }> {
  const argv = ['-p', '--model', 'haiku', '--no-session-persistence', '--setting-sources', '', '--settings', '{"disableAllHooks":true}',
    '--strict-mcp-config', '--tools', '', '--system-prompt', DIGEST_SYSTEM, '--output-format', 'json', digestPrompt(command, names)]
  return new Promise((resolve, reject) => {
    // `--bare` would also skip the CLAUDE.md files but needs an API key (it ignores the login), so the env switch does it.
    const child = execFile('claude', argv, { cwd, timeout: 90_000, maxBuffer: 4 << 20, env: { ...process.env, CLAUDE_CODE_DISABLE_CLAUDE_MDS: '1' } }, (err, stdout) => {
      if (err) return reject(err)
      try {
        const outer = JSON.parse(stdout)
        if (outer.is_error === true) return reject(new Error(`claude reported an error: ${String(outer.result).slice(0, 200)}`))
        resolve({ text: String(outer.result), usd: Number(outer.total_cost_usd ?? 0) })
      } catch {
        reject(new Error(`reply: ${String(stdout).slice(0, 200)}`))
      }
    })
    child.stdin?.end()
  })
}

async function pool<T>(items: T[], n: number, fn: (t: T) => Promise<void>) {
  let i = 0
  await Promise.all(Array.from({ length: n }, async () => {
    while (i < items.length) await fn(items[i++]!)
  }))
}

const pct = (sorted: number[], q: number) => (sorted.length === 0 ? NaN : sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))]!)
const mean = (xs: number[]) => (xs.length === 0 ? NaN : xs.reduce((s, x) => s + x, 0) / xs.length)

async function main() {
  const { file, out, limit } = args()
  mkdirSync(out, { recursive: true })
  // An empty working folder keeps the claude subprocess away from any CLAUDE.md.
  const quiet = join(out, 'cwd')
  if (!existsSync(quiet)) mkdirSync(quiet)
  const rows: Row[] = readFileSync(file, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l) as Row).filter(r => r.label === 'leak').slice(0, limit)
  const results: Result[] = rows.map(r => ({ ...r, names: [...new Set(r.command.match(NAME_SHAPE) ?? [])] }))
  // Calls run concurrently, so each latency includes contention from the others: read it as an upper bound on one call alone.
  await pool(results, 4, async r => {
    const t0 = Date.now()
    try {
      const a = await ask(r.command, r.names, quiet)
      r.ms = Date.now() - t0
      r.answer = a.text
      r.usd = a.usd
      const d = parseDigest(a.text)
      if (d) Object.assign(r, { does: d.does, risk: d.risk })
    } catch (e) {
      r.ms = Date.now() - t0
      r.error = String(e)
    }
  })
  writeFileSync(join(out, 'digests.jsonl'), results.map(r => JSON.stringify(r)).join('\n') + '\n')
  const n = results.length
  const parsed = results.filter(r => r.does !== undefined)
  // Failed and timed-out calls stay in: dropping them would make the latency look better than it is.
  const ms = results.map(r => r.ms!).sort((a, b) => a - b)
  const usd = results.reduce((s, r) => s + (r.usd ?? 0), 0)
  console.log(`${n} leak commands; parsed ${parsed.length} (${((100 * parsed.length) / n).toFixed(1)}%); errors ${results.filter(r => r.error).length}`)
  console.log(`latency ms: p50 ${pct(ms, 0.5)}, p95 ${pct(ms, 0.95)}; over ${DEADLINE_MS} ms: ${ms.filter(x => x > DEADLINE_MS).length} of ${ms.length} (${((100 * ms.filter(x => x > DEADLINE_MS).length) / Math.max(1, ms.length)).toFixed(1)}%)`)
  console.log(`mean length: does ${mean(parsed.map(r => r.does!.length)).toFixed(0)}, risk ${mean(parsed.map(r => r.risk!.length)).toFixed(0)}; cost $${usd.toFixed(4)}`)
}

main().catch(e => { console.error(e); process.exit(1) })
