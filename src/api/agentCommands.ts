import { type CommandLevel, isCommandLevel } from '@/lib/agent/commands'
import { agentQueryKeys } from './agent'
import { webClient } from './client'

const BASE = '/agent/api/commands'

/** A bot as the commands routes name it: its id, or `builtin` for the built-in bot. */
export type CommandBotRef = number | 'builtin'

export interface CommandLevelChoice {
  level: CommandLevel
  label: string
  /** What the level means for every tool. */
  approval_hint: string
}

/** A bot's approval level, and what each one means. */
export interface CommandSettings {
  approval_level: CommandLevel
  /** The level in words. */
  approval_label: string
  /** How orders are approved at every level. */
  orders_kept: string
  levels: CommandLevelChoice[]
}

export interface CommandSettingsChange {
  level: CommandLevel
}

type Raw = Record<string, unknown>

function record(value: unknown): Raw {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Raw) : {}
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function dataOf(body: unknown): unknown {
  return record(body).data
}

function readLevels(value: unknown): CommandLevelChoice[] {
  if (!Array.isArray(value)) return []
  return value.flatMap((entry) => {
    const item = record(entry)
    return isCommandLevel(item.level)
      ? [{ level: item.level, label: text(item.label), approval_hint: text(item.approval_hint) }]
      : []
  })
}

function readCommandSettings(value: unknown): CommandSettings {
  const raw = record(value)
  return {
    approval_level: isCommandLevel(raw.approval_level) ? raw.approval_level : 'ask',
    approval_label: text(raw.approval_label),
    orders_kept: text(raw.orders_kept),
    levels: readLevels(raw.levels),
  }
}

function botPath(bot: CommandBotRef): string {
  return `${BASE}/bots/${encodeURIComponent(String(bot))}`
}

export async function getCommandSettings(bot: CommandBotRef): Promise<CommandSettings> {
  const response = await webClient.get(botPath(bot))
  return readCommandSettings(dataOf(response.data))
}

export async function putCommandSettings(
  bot: CommandBotRef,
  change: CommandSettingsChange
): Promise<CommandSettings> {
  const response = await webClient.put(botPath(bot), change)
  return readCommandSettings(dataOf(response.data))
}

/** A chat's own approval level, and its bot's that it follows when it has none. */
export interface ChatCommandLevel {
  /** The chat's own level; null follows its bot. */
  level: CommandLevel | null
  /** The level the chat runs at now, in words. */
  label: string
  bot_level: CommandLevel
  /** The bot's level in words. */
  bot_label: string
}

export async function getChatCommandLevel(conversationId: number): Promise<ChatCommandLevel> {
  const response = await webClient.get(`${BASE}/conversations/${conversationId}/level`)
  const raw = record(dataOf(response.data))
  return {
    level: isCommandLevel(raw.level) ? raw.level : null,
    label: text(raw.label),
    bot_level: isCommandLevel(raw.bot_level) ? raw.bot_level : 'ask',
    bot_label: text(raw.bot_label),
  }
}

/** A chat's own approval level, null to follow its bot. */
export async function putChatCommandLevel(
  conversationId: number,
  level: CommandLevel | null
): Promise<void> {
  await webClient.put(`${BASE}/conversations/${conversationId}/level`, { level })
}

export const commandQueryKeys = {
  settings: (bot: CommandBotRef) => [...agentQueryKeys.all, 'commands', String(bot)] as const,
  chats: () => [...agentQueryKeys.all, 'commands', 'chat'] as const,
  chat: (conversationId: number) =>
    [...agentQueryKeys.all, 'commands', 'chat', conversationId] as const,
}
