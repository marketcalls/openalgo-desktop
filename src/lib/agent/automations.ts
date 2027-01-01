import type { ReportChannel, SendPlaces } from '@/api/agent'

/** What each "Also send to" channel is called. */
export const CHANNEL_LABELS: Record<ReportChannel, string> = {
  telegram: 'Telegram',
  whatsapp: 'WhatsApp',
  slack: 'Slack',
  discord: 'Discord',
}

const PLACE_WORDS = { direct: 'direct message', webhook: 'alert channel' }

/** `Slack (direct message)`: a channel and, for Slack or Discord, where it reaches the trader. */
export function channelWords(channel: ReportChannel, places: SendPlaces = {}): string {
  const place = places[channel]
  return place ? `${CHANNEL_LABELS[channel]} (${PLACE_WORDS[place]})` : CHANNEL_LABELS[channel]
}

/** The channels, in the order they are offered. */
export const REPORT_CHANNELS: readonly ReportChannel[] = [
  'telegram',
  'whatsapp',
  'slack',
  'discord',
]
