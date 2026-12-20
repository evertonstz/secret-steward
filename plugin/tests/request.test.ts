import { expect, test } from 'claude-code/testing'

import { requestView, underBox } from '../hooks/lib/request.js'
import { drawnText, gate, mountAsk, mountGroup, mountRequestRow, request, rowWait, secretsOf, START, type Surface, type World, world } from './world.js'

// ---- Claude's request for a new secret (D72) ----

const RULES = [{ kind: 'block', rule: 'live mode never' }, { kind: 'ask', rule: `refunds need me ${'and time '.repeat(20)}`.trim() }]
const INPUT = { base_name: 'shop_key', description: 'Key of the made-up shop', level: 'always', programs: ['/usr/bin/curl'], rules: RULES }
const AUTHOR = 'written by Claude'
/** A request asks the helper first, which takes the test clock a few turns. */
const settled = async (w: World) => {
  for (let i = 0; i < 5; i++) await w.clock.settle()
}

test('the box says what, how guarded, with which programs and every rule whole; the question under it names the secret and counts', () => {
  const asked = { name: 'SHOP_KEY_a1b2c3', description: 'Key of the shop', level: 'always' as const, programs: ['/usr/bin/curl'], rules: [{ kind: 'block' as const, text: 'no live mode' }] }
  expect(requestView(asked)).toEqual({
    name: 'SHOP_KEY_a1b2c3',
    fields: [
      { label: 'What it is', lines: ['Key of the shop'] },
      { label: 'Guard', lines: ['Always ask: every command waits for your touch'] },
      { label: 'Only with', lines: ['/usr/bin/curl'] },
    ],
    rules: [{ kind: 'block', text: 'no live mode' }],
  })
  expect(underBox(asked)).toBe("Add SHOP_KEY_a1b2c3? Claude's request is in the box above: 1 program, 1 rule (1 block, 0 ask). If you add it, you type its value next.")
  expect(underBox({ name: 'A_aaaaaa', description: 'd' })).toBe("Add A_aaaaaa? Claude's request is in the box above: any program, no rules. If you add it, you type its value next.")
  expect(requestView({ name: 'A_aaaaaa', description: 'd' }).fields.map(f => f.lines)).toEqual([['d'], ['any program']])
})

for (const surface of ['terminal', 'desktop'] as Surface[]) {
  test(`${surface}: the row shows the request in a box in place of its raw input, and the dialog is short; both end with the answer`, async ($, on) => {
    const w = world(on)
    await $.session.start(START)
    rowWait.manual = true
    const release = gate(w)
    const pending = request($, INPUT)
    await settled(w)
    // The dialog opens once its box is there, not before.
    expect(w.asks).toEqual([])
    const row = await mountRequestRow($, surface, 'r1', INPUT)
    const drawn = await drawnText(row)
    for (const text of [AUTHOR, INPUT.description, '/usr/bin/curl', RULES[0]!.rule, RULES[1]!.rule]) expect(drawn).toContain(text)
    expect(drawn).not.toContain('base_name')
    await settled(w)
    const full = w.asks[0]!.question
    const dialog = await mountAsk($, surface, full)
    expect(w.drawnQuestions.at(-1)).toContain('in the box above: 1 program, 2 rules (1 block, 1 ask)')
    await dialog.unmount()
    // The question about the level comes next, and the box stays above it.
    const second = gate(w)
    release()
    await settled(w)
    expect(w.asks[1]!.question).toContain('ask for your touch?')
    expect(await drawnText(row)).toContain(AUTHOR)
    // A folded group would hide the box.
    const group = await mountGroup($, surface, ['r1'])
    expect(w.groupExpanded.at(-1)).toBe(true)
    await group.unmount()
    await row.unmount()
    second()
    await pending
    expect(secretsOf(w).find(s => s.base === 'SHOP_KEY')!.rules.length).toBe(2)
    const after = await mountRequestRow($, surface, 'r1', INPUT)
    expect(await drawnText(after)).not.toContain(AUTHOR)
    await after.unmount()
    const late = await mountAsk($, surface, full, 'ask-late')
    expect(w.drawnQuestions.at(-1)).toBe(full)
    await late.unmount()
  })
}

test('a dialog on a surface that drew no box holds the whole request', async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const release = gate(w)
  const pending = request($, INPUT)
  await settled(w)
  const row = await mountRequestRow($, 'terminal', 'r1', INPUT)
  await settled(w)
  const phone = await mountRequestRow($, 'mobile', 'r1', INPUT)
  expect(await drawnText(phone)).not.toContain(AUTHOR)
  const dialog = await mountAsk($, 'mobile', w.asks[0]!.question)
  expect(w.drawnQuestions.at(-1)).toContain(RULES[1]!.rule)
  for (const ui of [dialog, phone, row]) await ui.unmount()
  release()
  await pending
})

test("a subagent's request gets no box, and a dismissed dialog leaves none behind", async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  const release = gate(w)
  const pending = request($, { ...INPUT, agentId: 'a1' })
  await settled(w)
  expect(w.asks.length).toBe(1)
  const row = await mountRequestRow($, 'terminal', 'r1', INPUT)
  expect(await drawnText(row)).not.toContain(AUTHOR)
  await row.unmount()
  release()
  await pending
  w.askAnswer = 'reject'
  await request($, { ...INPUT, base_name: 'other_key' })
  const after = await mountRequestRow($, 'terminal', 'r1', INPUT)
  expect(await drawnText(after)).not.toContain(AUTHOR)
  await after.unmount()
})
