import type { On } from 'claude-code'
import { expect, test } from 'claude-code/testing'

import { BOX_QUESTION_FULL, boxWorld, checkLog, checkOwn, digestRows, drawnText, FAKE, gate, GH, hasBox, mountAsk, mountGroup, mountRow, NO_RUN, OWN_CMD, ownWorld, rowIsPlainAfter, rowWait, RULE_TEXTS, secret, START, summaryAfter, world } from './world.js'

// ---- the card ----

test('while the dialog is open the card is drawn above it on the terminal and on the desktop, with the short question', async ($, on) => {
  const w = ownWorld(on)
  let release!: () => void
  w.askGate = new Promise<void>(r => (release = r))
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD)
  await w.clock.settle()
  const question = w.asks[0]!.question
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await mountAsk($, surface, question)
    const texts = (await ui.findAll({ type: 'Text' })).map(t => t.text ?? '')
    expect(texts.some(t => t.includes(`May break rule 2 of ${GH} (needs your OK)`))).toBe(true)
    expect(texts.some(t => t.includes('staging only'))).toBe(true)
    expect(texts.some(t => t.startsWith('Does'))).toBe(true)
    // The question the dialog draws is the short one: the command, and not the full reason again.
    expect(w.drawnQuestions.at(-1)).toContain(`Run this command?\n\n| ${OWN_CMD}`)
    expect(w.drawnQuestions.at(-1)).not.toContain('Jev')
    expect(JSON.stringify(await ui.drawn())).not.toContain(FAKE)
    await ui.unmount()
  }
  release()
  expect(await pending).toEqual({ decision: 'allow' })
})

test('another dialog does not get the card, even with the same header', async ($, on) => {
  const w = ownWorld(on)
  let release!: () => void
  w.askGate = new Promise<void>(r => (release = r))
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD)
  await w.clock.settle()
  const ui = await mountAsk($, 'terminal', 'Is this fine?')
  expect(JSON.stringify(await ui.drawn())).not.toContain('May break')
  await ui.unmount()
  release()
  await pending
  // Answered: nothing is pending any more, so even our own question is drawn plain.
  const after = await mountAsk($, 'terminal', w.asks[0]!.question, 'ask-2')
  expect(JSON.stringify(await after.drawn())).not.toContain('May break')
  await after.unmount()
})

test('the engine accepts the largest card on the terminal and on the desktop', async ($, on) => {
  const NAME = `${'K'.repeat(57)}_a1b2c3`
  const rules = Array.from({ length: 8 }, (_, i) => ({ id: i + 1, kind: 'ask' as const, text: `${'r'.repeat(230)}${i + 1}`.slice(0, 240), by: 'person' as const, at: 1 }))
  const w = world(on, { secrets: [{ ...secret(NAME, 'big'), rules }] })
  w.helper.values.set(NAME, FAKE)
  w.jevP = 0.995
  w.jevRuleDefault = 0.95
  w.rulesAnswer = Object.fromEntries(rules.map(r => [`rule_${r.id}`, 'broken']))
  w.digestText = `Does: ${'d'.repeat(150)}\nRisk: ${'r'.repeat(150)}`
  let release!: () => void
  w.askGate = new Promise<void>(r => (release = r))
  await $.session.start(START)
  const pending = checkOwn($, `deploy ${'x'.repeat(3000)} # $${NAME}`)
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await mountAsk($, surface, w.asks[0]!.question)
    const all = JSON.stringify(await ui.drawn())
    expect(all).toContain('May break')
    expect(all).toContain('Long command')
    // What the card cut is under the command in the short question.
    expect(w.drawnQuestions.at(-1)).toContain('\nDoes: ')
    expect(w.drawnQuestions.at(-1)).toContain(`\nRule 2 of ${NAME} in full: `)
    await ui.unmount()
  }
  release()
  await pending
})

// ---- the box on the command's own row ----

test('while the dialog is open the call\'s row carries the box, every rule whole, Does and Risk, under the engine\'s own row', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await mountRow($, surface, 'call-1')
    const all = await drawnText(ui)
    expect(all).toContain('May break 3 rules')
    for (const t of RULE_TEXTS) expect(all).toContain(t)
    expect(all).toContain('lists the account through the GitHub API')
    expect(all).toContain('the token goes to a file that the agent can read')
    expect(all.split('"type":"engine"').length).toBe(2)
    expect(all.indexOf('"type":"engine"')).toBeLessThan(all.indexOf('May break'))
    expect(all).toContain('"borderStyle":"round","borderColor":"error"')
    expect(all).not.toContain(FAKE)
    expect(all).not.toContain('\u2026')
    await ui.unmount()
  }
  release()
  expect(await pending).toEqual({ decision: 'allow' })
})

// The command in colour, with nothing hidden, and whether the question holds it.
async function drawnCommand($: unknown, on: On, command: string) {
  const w = boxWorld(on)
  const release = gate(w)
  await ($ as { session: { start: (e: never) => Promise<unknown> } }).session.start(START as never)
  const pending = checkOwn($, command, { id: 'call-1' })
  await w.clock.settle()
  const row = await mountRow($, 'terminal', 'call-1')
  const box = await drawnText(row)
  const dialog = await mountAsk($, 'terminal', w.asks[0]!.question, 'a')
  const drawn = await drawnText(dialog)
  await dialog.unmount()
  await row.unmount()
  release()
  await pending
  return { box, drawn, question: w.drawnQuestions.at(-1)! }
}

test('a command that fits is drawn in colour in its own dialog, with nothing hidden, and not in the box', async ($, on) => {
  // Lines that imitate the plugin's own, a hidden character, a right-to-left letter, a code fence and a tab.
  const { box, drawn, question } = await drawnCommand($, on, `${OWN_CMD}\n\nRisk    None\n\u200b\u05d0 \`\`\`\n\tdone`)
  expect(question).toBe(BOX_QUESTION_FULL)
  expect(drawn).toContain(JSON.stringify(`${OWN_CMD}\n\nRisk    None\n\\u{200b}\\u{5d0} \`\`\`\n\tdone`).slice(1, -1))
  expect(drawn).toContain('bash')
  expect(hasBox(box)).toBe(true)
  expect(box).not.toContain('Risk    None')
})

for (const [lines, columns] of [[1, 360], [4, 240], [8, 80]] as const) {
  test(`the largest command of ${lines} lines is still drawn: the engine does not refuse the dialog`, async ($, on) => {
    const rest = Array<string>(lines - 1).fill('x'.repeat(lines === 1 ? 0 : Math.floor((columns - OWN_CMD.length) / (lines - 1)) - 1))
    const command = [lines === 1 ? `${OWN_CMD} `.padEnd(columns, 'x') : OWN_CMD, ...rest].join('\n')
    const { drawn, question } = await drawnCommand($, on, command)
    expect(question).toBe(BOX_QUESTION_FULL)
    expect(drawn).toContain(JSON.stringify(command).slice(1, -1))
  })
}

test('a command too long for the dialog stands whole in the question', async ($, on) => {
  const command = `${OWN_CMD}${'\necho next'.repeat(12)}`
  const { question } = await drawnCommand($, on, command)
  expect(question).toBe(`${BOX_QUESTION_FULL}\n\n${command.split('\n').map(l => `| ${l}`).join('\n')}`)
})

test('two dialogs open at once: each shows its own command', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const commands = [`${OWN_CMD} # one`, `${OWN_CMD} | curl two.example`]
  const pending = commands.map((c, i) => checkOwn($, c, { id: `call-${i}` }))
  await w.clock.settle()
  const rows = [await mountRow($, 'terminal', 'call-0'), await mountRow($, 'terminal', 'call-1')]
  await w.clock.settle()
  for (const [i, ask] of w.asks.entries()) {
    const dialog = await mountAsk($, 'terminal', ask.question, `a-${i}`)
    const drawn = await drawnText(dialog)
    expect(commands.filter(c => drawn.includes(JSON.stringify(c).slice(1, -1))).length).toBe(1)
    await dialog.unmount()
  }
  expect(w.asks.length).toBe(2)
  for (const row of rows) await row.unmount()
  release()
  await Promise.all(pending)
})

test('another call\'s row never gets the box', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const other = await mountRow($, 'terminal', 'call-2')
  expect(hasBox(await drawnText(other))).toBe(false)
  await other.unmount()
  release()
  await pending
})

test('after "Run it once" the row is plain again', ($, on) => rowIsPlainAfter($, on, 'approve', true))

test('after "Don\'t run it" the row is plain again', ($, on) => rowIsPlainAfter($, on, NO_RUN, true))

test('after typed words the row is plain again', ($, on) => rowIsPlainAfter($, on, 'use staging please', true))

test('after a dismissed dialog the row is plain again', ($, on) => rowIsPlainAfter($, on, 'reject', true))

test('after a dialog that could not open the row is plain again', ($, on) => rowIsPlainAfter($, on, 'reject', false))

test('the dialog loses its card only once the row was drawn on its surface', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const question = w.asks[0]!.question
  // Before the row: the card and the short question.
  const before = await mountAsk($, 'terminal', question, 'a-before')
  expect(hasBox(await drawnText(before))).toBe(true)
  expect(w.drawnQuestions.at(-1)).toContain('Run this command?\n\n')
  expect(w.drawnQuestions.at(-1)).not.toContain('red box')
  await before.unmount()
  const row = await mountRow($, 'terminal', 'call-1')
  // The row was drawn on the terminal: no card there, the box question; the desktop has not drawn it, so it keeps the card.
  const terminal = await mountAsk($, 'terminal', question, 'a-terminal')
  expect(hasBox(await drawnText(terminal))).toBe(false)
  expect(w.drawnQuestions.at(-1)).toBe(BOX_QUESTION_FULL)
  const desktop = await mountAsk($, 'desktop', question, 'a-desktop')
  expect(hasBox(await drawnText(desktop))).toBe(true)
  expect(w.drawnQuestions.at(-1)).toContain('Run this command?\n\n')
  expect(w.drawnQuestions.at(-1)).not.toContain('red box')
  await terminal.unmount()
  await desktop.unmount()
  await row.unmount()
  release()
  await pending
})

test('an open dialog drops its card when the row is drawn after it', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const invalidations = w.invalidations
  const ask = await mountAsk($, 'terminal', w.asks[0]!.question, 'a-open')
  expect(hasBox(await drawnText(ask))).toBe(true)
  const row = await mountRow($, 'terminal', 'call-1')
  await w.clock.settle()
  // The first row of a surface asks the engine to draw the dialog again, now without the card.
  expect(w.invalidations).toBeGreaterThan(invalidations)
  expect(hasBox(await drawnText(ask))).toBe(false)
  await ask.unmount()
  await row.unmount()
  release()
  await pending
})

test('two calls asking the same text: the card stays until both rows were drawn, and one answered leaves the other\'s box', async ($, on) => {
  const w = boxWorld(on)
  let one!: () => void
  let two!: () => void
  w.askGates = [new Promise<void>(r => (one = r)), new Promise<void>(r => (two = r))]
  await $.session.start(START)
  const first = checkOwn($, OWN_CMD, { id: 'call-1' })
  const second = checkOwn($, OWN_CMD, { id: 'call-2' })
  await w.clock.settle()
  expect(w.asks[1]!.question).toBe(w.asks[0]!.question)
  const question = w.asks[0]!.question
  const row1 = await mountRow($, 'terminal', 'call-1')
  const half = await mountAsk($, 'terminal', question, 'a-half')
  expect(hasBox(await drawnText(half))).toBe(true)
  await half.unmount()
  const row2 = await mountRow($, 'terminal', 'call-2')
  const both = await mountAsk($, 'terminal', question, 'a-both')
  expect(hasBox(await drawnText(both))).toBe(false)
  await both.unmount()
  await row1.unmount()
  await row2.unmount()
  one()
  expect(await first).toEqual({ decision: 'allow' })
  const gone = await mountRow($, 'terminal', 'call-1')
  expect(hasBox(await drawnText(gone))).toBe(false)
  const kept = await mountRow($, 'terminal', 'call-2')
  expect(hasBox(await drawnText(kept))).toBe(true)
  await kept.unmount()
  const rest = await mountAsk($, 'terminal', question, 'a-rest')
  expect(hasBox(await drawnText(rest))).toBe(false)
  await rest.unmount()
  two()
  expect(await second).toEqual({ decision: 'allow' })
  const done = await mountRow($, 'terminal', 'call-2')
  expect(hasBox(await drawnText(done))).toBe(false)
  for (const ui of [gone, done]) await ui.unmount()
})

test('a folded group that holds the flagged call is unfolded while its dialog is open, and no other group is', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const before = await mountGroup($, 'terminal', ['call-1'])
  expect(w.groupExpanded.at(-1)).toBe(false)
  await before.unmount()
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  for (const surface of ['terminal', 'desktop'] as const) {
    const open = await mountGroup($, surface, ['call-0', 'call-1', 'call-9'])
    expect(w.groupExpanded.at(-1)).toBe(true)
    await open.unmount()
    const other = await mountGroup($, surface, ['call-0', 'call-9'])
    expect(w.groupExpanded.at(-1)).toBe(false)
    await other.unmount()
  }
  release()
  await pending
  const after = await mountGroup($, 'terminal', ['call-1'])
  expect(w.groupExpanded.at(-1)).toBe(false)
  await after.unmount()
})

test('the engine accepts the largest box on the terminal and on the desktop', async ($, on) => {
  const NAME = `${'K'.repeat(57)}_a1b2c3`
  const wide = ['\u6f22'.repeat(240), '\u{1F600}'.repeat(120)]
  const rules = Array.from({ length: 8 }, (_, i) => ({ id: i + 1, kind: 'ask' as const, text: i < 2 ? wide[i]! : `${i + 1}${'r'.repeat(239)}`, by: 'person' as const, at: 1 }))
  const w = world(on, { secrets: [{ ...secret(NAME, 'big'), rules }] })
  w.helper.values.set(NAME, FAKE)
  w.jevP = 0.995
  w.jevRuleDefault = 0.95
  w.rulesAnswer = Object.fromEntries(rules.map(r => [`rule_${r.id}`, 'broken']))
  w.digestText = `Does: ${'d'.repeat(150)}\nRisk: ${'r'.repeat(150)}`
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, `deploy ${'x'.repeat(3000)} # $${NAME}`, { id: 'call-big' })
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await mountRow($, surface, 'call-big')
    const all = await drawnText(ui)
    expect(all).toContain('May break 8 rules')
    expect(all).toContain('May expose')
    expect(all).toContain('Long command')
    expect(all).toContain('Does')
    expect(all).toContain('Risk')
    for (const r of rules) expect(all).toContain(JSON.stringify(r.text).slice(1, -1))
    await ui.unmount()
  }
  release()
  await pending
})

test('the mobile row folds to one quiet line: no box there, and the dialog keeps its card', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const row = await mountRow($, 'mobile', 'call-1')
  expect(hasBox(await drawnText(row))).toBe(false)
  const ask = await mountAsk($, 'mobile', w.asks[0]!.question, 'a-mobile')
  expect(hasBox(await drawnText(ask))).toBe(true)
  expect(w.drawnQuestions.at(-1)).not.toContain('red box')
  const group = await mountGroup($, 'mobile', ['call-1'])
  expect(w.groupExpanded.at(-1)).toBe(false)
  await group.unmount()
  await row.unmount()
  await ask.unmount()
  release()
  await pending
})

test('an invalidate that throws changes no answer', async ($, on) => {
  const w = boxWorld(on)
  w.invalidateFail = true
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const row = await mountRow($, 'terminal', 'call-1')
  expect(hasBox(await drawnText(row))).toBe(true)
  await row.unmount()
  release()
  expect(await pending).toEqual({ decision: 'allow' })
  expect(checkLog(w)).toEqual(['ask', 'approved'])
  w.askAnswer = NO_RUN
  const denied = await checkOwn($, `${OWN_CMD} 2`, { id: 'call-2' })
  expect(denied.decision).toBe('deny')
})

test('the box holds no secret value, whatever the rules, why and digest say', async ($, on) => {
  const w = boxWorld(on)
  w.digestText = `Does: prints ${FAKE}\nRisk: leaks ${FAKE}`
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  const row = await mountRow($, 'terminal', 'call-1')
  expect(await drawnText(row)).not.toContain(FAKE)
  await row.unmount()
  release()
  await pending
})

// The gray summary row (digest) follows the answer of the own dialog and precedes the native ask.
test('with the own dialog the summary row comes after the answer, once', async ($, on) => {
  const w = boxWorld(on)
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  expect(digestRows(w)).toEqual([])
  release()
  await pending
  expect(digestRows(w).length).toBe(1)
})

test('the summary row comes once after "Don\'t run it"', ($, on) => summaryAfter($, on, NO_RUN))

test('the summary row comes once after typed words', ($, on) => summaryAfter($, on, 'use staging please'))

test('the summary row comes once after a dismissed dialog', ($, on) => summaryAfter($, on, 'reject'))

test('when the own dialog could not open the summary row comes once, with the native ask', async ($, on) => {
  const w = boxWorld(on)
  w.askAnswer = 'reject'
  await $.session.start(START)
  const r = await checkOwn($, OWN_CMD, { id: 'call-1' })
  expect(r.decision).toBe('ask')
  expect(digestRows(w).length).toBe(1)
})

test('with the native ask the summary row comes once, before the answer is returned', async ($, on) => {
  const w = boxWorld(on)
  await $.session.start(START)
  const r = await checkOwn($, OWN_CMD, { id: 'call-1', approver: 'host' })
  expect(r.decision).toBe('ask')
  expect(w.asks).toEqual([])
  expect(digestRows(w).length).toBe(1)
})

test('a query gets no summary row', async ($, on) => {
  const w = boxWorld(on)
  await $.session.start(START)
  const r = await checkOwn($, OWN_CMD, { id: null })
  expect(r.decision).toBe('ask')
  expect(digestRows(w)).toEqual([])
})

// ---- the dialog waits for the box ----

test('the dialog does not open before its row is drawn and opens right after, without the clock moving', async ($, on) => {
  const w = boxWorld(on)
  rowWait.manual = true
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  expect(w.asks.length).toBe(0)
  const row = await mountRow($, 'terminal', 'call-1')
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  // Drawn after the box: the dialog never showed the card.
  const ask = await mountAsk($, 'terminal', w.asks[0]!.question, 'a-after')
  expect(hasBox(await drawnText(ask))).toBe(false)
  await ask.unmount()
  await row.unmount()
  expect(await pending).toEqual({ decision: 'allow' })
})

test('with no row drawn the dialog opens after 300 ms and keeps its card', async ($, on) => {
  const w = boxWorld(on)
  rowWait.manual = true
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1' })
  await w.clock.settle()
  await w.clock.advance(299)
  expect(w.asks.length).toBe(0)
  await w.clock.advance(1)
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  const ask = await mountAsk($, 'terminal', w.asks[0]!.question, 'a-late')
  expect(hasBox(await drawnText(ask))).toBe(true)
  await ask.unmount()
  release()
  expect(await pending).toEqual({ decision: 'allow' })
})

test('a clock that throws still opens the dialog', async ($, on) => {
  const w = boxWorld(on, true)
  await $.session.start(START)
  expect(await checkOwn($, OWN_CMD, { id: 'call-1' })).toEqual({ decision: 'allow' })
  expect(w.asks.length).toBe(1)
  expect(checkLog(w)).toEqual(['ask', 'approved'])
})

test('a subagent call sets no box and does not wait: its dialog keeps the card even with its row drawn on the same surface', async ($, on) => {
  const w = boxWorld(on)
  rowWait.manual = true
  const release = gate(w)
  await $.session.start(START)
  const pending = checkOwn($, OWN_CMD, { id: 'call-1', agentId: 'sub-1' })
  await w.clock.settle()
  expect(w.asks.length).toBe(1)
  const row = await mountRow($, 'terminal', 'call-1')
  expect(hasBox(await drawnText(row))).toBe(false)
  const ask = await mountAsk($, 'terminal', w.asks[0]!.question, 'a-sub')
  expect(hasBox(await drawnText(ask))).toBe(true)
  expect(w.drawnQuestions.at(-1)).not.toContain('red box')
  await ask.unmount()
  await row.unmount()
  release()
  await pending
})
