import type { EngineInterface } from 'claude-code'

import { type Card, type CardRow, padLabel } from './lib/card.js'
import type { ListRow } from './lib/list.js'
import { REQUEST_AUTHOR, REQUEST_TITLE, type RequestView, RULES_HINT } from './lib/request.js'

const TONE_COLOR = { danger: 'error', warn: 'warning', plain: undefined, dim: undefined, rule: undefined, ask: undefined } as const
const LABEL_COLOR = { danger: 'error', warn: 'warning', plain: 'suggestion', dim: undefined, rule: 'error', ask: 'warning' } as const

type Render = Parameters<EngineInterface['ui']['resolve']>[0]
type Elements = ReturnType<EngineInterface['ui']['resolve']>

/** One row of the card: a heading, a dim line, or a text with an optional bold label. */
function drawRow({ Text }: Elements, r: CardRow, key: string) {
  if (r.tone === 'dim') return <Text key={key} dimColor>{r.text}</Text>
  if (r.bold === true) return <Text key={key} color="error" weight="bold">{r.text}</Text>
  const color = TONE_COLOR[r.tone]
  if (r.label === undefined) return <Text key={key} color={color}>{r.text}</Text>
  return (
    <Text key={key} color={color}>
      <Text weight="bold" color={LABEL_COLOR[r.tone]}>{padLabel(r.label)}</Text>
      {r.text}
    </Text>
  )
}

// The longest label, `What it is` of a request, and room after it.
const LABEL_COLUMN = 12

/** A row of a box with its label in a column of its own: a long text wraps under its own start. */
function drawLabelled({ Box, Text }: Elements, r: CardRow, label: string) {
  return (
    <Box flexDirection="row">
      <Box width={LABEL_COLUMN} flexShrink={0}><Text weight="bold" color={LABEL_COLOR[r.tone]}>{label}</Text></Box>
      <Box flexGrow={1} flexShrink={1}><Text color={TONE_COLOR[r.tone]}>{r.text}</Text></Box>
    </Box>
  )
}

/**
 * The approval card (D31) above the engine's own dialog `inner`, which the tree holds once. The card's rows are counted
 * by `countRows`; a tree past the terminal's rows is refused whole, so nothing here may add a row.
 */
export function drawCard($: EngineInterface, e: Render, card: Card, inner: unknown) {
  const el = $.ui.resolve(e)
  const { Box } = el
  return (
    <Box flexDirection="column">
      <Box borderStyle="round" borderColor="error" paddingX={1} flexDirection="column">
        {card.rows.map((r, i) => drawRow(el, r, String(i)))}
      </Box>
      {inner as never}
    </Box>
  )
}

/**
 * The approval box under a call's own transcript row `inner` (held once): every row whole, in the transcript, where no row limit applies.
 */
export function drawBox($: EngineInterface, e: Render, rows: readonly CardRow[], inner: unknown) {
  const el = $.ui.resolve(e)
  const { Box } = el
  return (
    <Box flexDirection="column">
      {inner as never}
      <Box borderStyle="round" borderColor="error" paddingX={1} flexDirection="column">
        {rows.map((r, i) => (
          <Box key={String(i)} marginTop={r.gap === true ? 1 : 0}>{r.label === undefined ? drawRow(el, r, 't') : drawLabelled(el, r, r.label)}</Box>
        ))}
      </Box>
    </Box>
  )
}

/**
 * The command in colour (D70), as `visible` left it, in a frame of its own above the engine's dialog `inner`. In one tree with the
 * question it belongs to: two dialogs can be open, and where this tree is refused the engine draws the question that holds the command.
 */
export function drawCommand($: EngineInterface, e: Render, command: string, inner: unknown) {
  const { Box, Code } = $.ui.resolve(e)
  return (
    <Box flexDirection="column">
      <Box borderStyle="round" paddingX={1} flexDirection="column">
        <Code source={command} language="bash" />
      </Box>
      {inner as never}
    </Box>
  )
}

/** Claude's request for a new secret (D72): a long text wraps under its own start, and each rule stands apart. */
export function drawRequest($: EngineInterface, e: Render, v: RequestView) {
  const { Box, Text } = $.ui.resolve(e)
  return (
    <Box borderStyle="round" borderColor="suggestion" paddingX={1} flexDirection="column">
      <Text><Text weight="bold">{`${REQUEST_TITLE}  `}</Text><Text weight="bold" color="suggestion">{v.name}</Text></Text>
      <Text dimColor>{REQUEST_AUTHOR}</Text>
      <Text> </Text>
      {v.fields.map(f => (
        <Box key={f.label} flexDirection="row">
          <Box width={LABEL_COLUMN} flexShrink={0}><Text dimColor>{f.label}</Text></Box>
          <Box flexGrow={1} flexShrink={1} flexDirection="column">{f.lines.map((l, i) => <Text key={String(i)}>{l}</Text>)}</Box>
        </Box>
      ))}
      {v.rules.length === 0 ? null : <Box marginTop={1}><Text><Text weight="bold">{'Rules  '}</Text><Text dimColor>{RULES_HINT}</Text></Text></Box>}
      {v.rules.map((r, i) => (
        <Box key={String(i)} flexDirection="row" marginTop={1}>
          <Box width={LABEL_COLUMN} flexShrink={0}><Text>{`  ${i + 1} `}<Text weight="bold" color={r.kind === 'block' ? 'error' : 'warning'}>{r.kind}</Text></Text></Box>
          <Box flexGrow={1} flexShrink={1}><Text>{r.text}</Text></Box>
        </Box>
      ))}
    </Box>
  )
}

const LIST_STYLE = {
  head: { weight: 'bold' },
  name: { weight: 'bold', color: 'suggestion' },
  dim: { dimColor: true },
  good: { color: 'success' },
  warn: { color: 'warning' },
  bad: { color: 'error' },
} as const

/** A `/secret` answer, with the reminder of an update under it. */
export function drawTip($: EngineInterface, e: Render, tip: string, inner: unknown) {
  const { Box, Text } = $.ui.resolve(e)
  return (
    <Box flexDirection="column">
      {inner as never}
      <Box paddingLeft={5} marginTop={1}><Text color="warning">{tip}</Text></Box>
    </Box>
  )
}

/** The answer of `/secret list` in colour. A long line wraps under its own start, not under the edge. */
export function drawList($: EngineInterface, e: Render, rows: readonly ListRow[]) {
  const { Box, Text } = $.ui.resolve(e)
  return (
    <Box flexDirection="row">
      <Box flexShrink={0} width={5}><Text dimColor>{'  \u23BF  '}</Text></Box>
      <Box flexDirection="column" flexGrow={1} flexShrink={1}>
        {rows.map((r, i) => (
          <Box key={String(i)} paddingLeft={r.indent}>
            <Text>{r.parts.length === 0 || r.parts.every(p => p.text === '') ? ' ' : r.parts.map((p, k) => <Text key={String(k)} {...(p.tone === undefined ? {} : LIST_STYLE[p.tone])}>{p.text}</Text>)}</Text>
          </Box>
        ))}
      </Box>
    </Box>
  )
}
