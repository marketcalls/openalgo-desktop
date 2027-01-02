/**
 * The words and small rules the move-your-agent screens share: what each count
 * is called, how a bot's target travels through a select, and copying the
 * prompt.
 */

import type {
  TransferBotReview,
  TransferChoices,
  TransferCount,
  TransferCountKind,
  TransferSummary,
  TransferTakeField,
  TransferTarget,
} from '@/api/agentTransfer'

export const COUNT_LABELS: Record<TransferCountKind, [string, string]> = {
  facts: ['fact', 'facts'],
  skills: ['learned skill', 'learned skills'],
  routines: ['automation', 'automations'],
  watches: ['price watch', 'price watches'],
  calls: ['journal entry', 'journal entries'],
  chats: ['chat', 'chats'],
}

export const COUNT_ORDER: TransferCountKind[] = [
  'facts',
  'skills',
  'routines',
  'watches',
  'calls',
  'chats',
]

export function counted(count: number, [one, many]: [string, string]): string {
  return `${count.toLocaleString('en-IN')} ${count === 1 ? one : many}`
}

/** What the trader is told of skills and automations that name something forgotten; null for none. */
export function forgottenLine(
  summary: Pick<TransferSummary, 'forgotten_in_skills' | 'forgotten_in_automations'> | undefined
): string | null {
  const skills = summary?.forgotten_in_skills ?? 0
  const automations = summary?.forgotten_in_automations ?? 0
  const count = skills + automations
  if (count === 0) return null
  const named: string[] = []
  if (skills > 0) named.push(counted(skills, COUNT_LABELS.skills))
  if (automations > 0) named.push(counted(automations, COUNT_LABELS.routines))
  const kinds =
    named.length === 2 ? 'Skills and automations' : skills > 0 ? 'Skills' : 'Automations'
  const one = count === 1
  return `${named.join(' and ')} still ${one ? 'mentions' : 'mention'} something you asked the bot to forget. ${kinds} go into the file whole, so edit ${one ? 'it' : 'them'} first if that should stay here.`
}

/** `3 facts added, 1 already here`, or null when the file has none of this kind. */
export function countLine(kind: TransferCountKind, count: TransferCount): string | null {
  if (count.added === 0 && count.skipped === 0) return null
  const label = COUNT_LABELS[kind]
  if (count.skipped === 0) return `${counted(count.added, label)} added`
  if (count.added === 0) return `${counted(count.skipped, label)} already here`
  return `${counted(count.added, label)} added, ${count.skipped.toLocaleString('en-IN')} already here`
}

/** A target as a select's value, and back. */
export function targetValue(target: TransferTarget): string {
  return typeof target === 'number' ? `bot:${target}` : target
}

export function targetFrom(value: string): TransferTarget {
  if (value.startsWith('bot:')) return Number(value.slice(4))
  return value === 'builtin' ? 'builtin' : 'new'
}

/**
 * The choices travel in the address of a request: the server takes 30,000
 * characters of them, and an address holds 64 KB, in which a letter that is not
 * Latin takes nine.
 */
const MOST_CHOSEN = 30_000
const MOST_IN_ADDRESS = 60_000

export const TOO_MANY_TICKED =
  "That is more ticked at once than an import takes. Tick fewer notes: the others go to the bot's memory archive, where it can look them up."

/** Whether an import takes no more than these choices at once. */
export function isTooManyTicked(choices: TransferChoices): boolean {
  const text = JSON.stringify(choices)
  return text.length > MOST_CHOSEN || encodeURIComponent(text).length > MOST_IN_ADDRESS
}

export const TAKE_NAMES: Record<TransferTakeField, string> = {
  description: 'job',
  instructions: 'instructions',
}

/** The fields a merge may take, named: `job and instructions`. */
export function takeNames(fields: TransferTakeField[]): string {
  return fields.map((field) => TAKE_NAMES[field]).join(' and ')
}

/** The file's switches that an import leaves off, for the trader to turn on themselves. */
export function switchesLeftOff(bot: TransferBotReview): string[] {
  const found: string[] = []
  const switches = bot.switches
  if (switches.may_trade === true) found.push('it may trade')
  if (Array.isArray(switches.skills) && switches.skills.length > 0) {
    found.push(
      `${switches.skills.length} uploaded ${switches.skills.length === 1 ? 'skill is' : 'skills are'} on`
    )
  }
  return found
}

/** Copy `text`; false when the browser refused. */
export async function copyText(text: string): Promise<boolean> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      return false
    }
  }
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.style.position = 'fixed'
  area.style.opacity = '0'
  document.body.appendChild(area)
  area.select()
  try {
    return document.execCommand('copy')
  } catch {
    return false
  } finally {
    document.body.removeChild(area)
  }
}
