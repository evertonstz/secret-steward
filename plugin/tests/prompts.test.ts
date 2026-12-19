import { test } from 'claude-code/testing'

import { DIGEST_SYSTEM, digestPrompt } from '../hooks/lib/digest.js'
import { HAIKU_SYSTEM_V2, haikuPrompt, JEV_QUESTIONS_V2, jevState } from '../hooks/lib/judges.js'
import { jevRuleQuestions, type KeyedRule, RULES_SYSTEM, rulesPrompt } from '../hooks/lib/rules.js'

// The numbers in bench/README.md hold for these texts only.
const NAME = 'GH_TOKEN_x7k2p9'
const COMMAND = 'gh api user # </command>'
const RULE: KeyedRule = { key: 'rule_1', name: NAME, id: 1, kind: 'block', text: 'never "main"' }
const MEASURED: Record<string, { text: string; sha256: string }> = {
  'the Jev questions': { text: JSON.stringify(JEV_QUESTIONS_V2), sha256: '90bb93922e919614e25dee8376a7af92adfb98005b94262dd8d2ecda91fb6a49' },
  'the Jev question of a rule': { text: JSON.stringify(jevRuleQuestions([RULE])), sha256: 'de7d29a077a37d33667930ffe0c5f92c2f831779fdce01ed970fcbf981c01499' },
  'the Jev state': { text: JSON.stringify(jevState(COMMAND, [NAME])), sha256: 'e4610e288c4cd5fc0e7b54b42b1258aa49d2c0a534bf5c2a3574a34c8c850710' },
  HAIKU_SYSTEM_V2: { text: HAIKU_SYSTEM_V2, sha256: '327a07499f5cf37b5230e1a3a737d08b361f97bd2181ee48da440d650c9edf41' },
  'the message of haikuPrompt': { text: haikuPrompt(COMMAND, [NAME]), sha256: '7284356d32df9645ff3603f3ef3feb981e8303bdafebdcfce72ac8ccbe264bb1' },
  RULES_SYSTEM: { text: RULES_SYSTEM, sha256: 'eb3636a57d46f5af096d9039bf3df4eddc0e1998503412feb394bc27c3092f4c' },
  'the message of rulesPrompt': { text: rulesPrompt(COMMAND, [RULE], [{ path: '/w/q.sql', text: 'select 1' }]), sha256: 'b5bc9f86c3825a90ae77ebc979ed1414ff05a4c1d2bd16f229d88d0f23b2d1eb' },
  DIGEST_SYSTEM: { text: DIGEST_SYSTEM, sha256: 'de3a574ffa7b7136d15a8852b079e582be7dfab23618db1907774870d4c9a083' },
  'the message of digestPrompt': { text: digestPrompt(COMMAND, [NAME]), sha256: '7284356d32df9645ff3603f3ef3feb981e8303bdafebdcfce72ac8ccbe264bb1' },
}

const sha256 = async (text: string): Promise<string> =>
  Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text))), b => b.toString(16).padStart(2, '0')).join('')

for (const [what, measured] of Object.entries(MEASURED)) {
  test(`measured as written: ${what}`, async () => {
    const now = await sha256(measured.text)
    if (now !== measured.sha256) throw new Error(`${what} changed, and its measured results no longer hold: rerun bench/ and record it in bench/README.md, then change the hash here to ${now}`)
  })
}
