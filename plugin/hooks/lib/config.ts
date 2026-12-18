import type { PluginOptions } from 'claude-code'

export type Config = { apiKey?: string; judgeModel: string; jevModel: string; baseUrl: string; promptTimeoutSec: number }

export const DEFAULTS: Config = {
  judgeModel: 'haiku',
  jevModel: 'jev-1.14.0',
  baseUrl: 'https://api.typesafe.ai/v1/systemone',
  promptTimeoutSec: 300,
}

const text = (options: PluginOptions, key: string): string | undefined => {
  const v = options[key]
  return typeof v === 'string' && v.trim() !== '' ? v.trim() : undefined
}

export function resolveConfig(options: PluginOptions): Config {
  const seconds = Number(options['promptTimeoutSec'])
  const config: Config = {
    judgeModel: text(options, 'judgeModel') ?? DEFAULTS.judgeModel,
    jevModel: text(options, 'jevModel') ?? DEFAULTS.jevModel,
    baseUrl: text(options, 'baseUrl') ?? DEFAULTS.baseUrl,
    promptTimeoutSec: Number.isFinite(seconds) && seconds >= 10 ? Math.min(seconds, 1800) : DEFAULTS.promptTimeoutSec,
  }
  const apiKey = text(options, 'apiKey')
  if (apiKey !== undefined) config.apiKey = apiKey
  return config
}
