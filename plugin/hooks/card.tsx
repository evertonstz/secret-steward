// What is drawn under the answer of `/secret`. The questions are drawn by the helper.
import type { EngineInterface } from 'claude-code'

import type { ListRow } from './lib/list.js'

type Render = Parameters<EngineInterface['ui']['resolve']>[0]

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
