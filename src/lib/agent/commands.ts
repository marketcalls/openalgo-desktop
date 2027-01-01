/**
 * The approval levels, as the server names them. The web has a third between
 * the two, which leaves an engine's commands to that engine's own reviewer;
 * the desktop has neither.
 */
export type CommandLevel = 'ask' | 'full'

export const COMMAND_LEVELS: readonly CommandLevel[] = ['ask', 'full']

export function isCommandLevel(value: unknown): value is CommandLevel {
  return COMMAND_LEVELS.some((level) => level === value)
}

const LEVEL_LABELS: Record<CommandLevel, string> = {
  ask: 'Ask for approval',
  full: 'Full access',
}

/** A level in words. */
export function levelLabel(level: CommandLevel): string {
  return LEVEL_LABELS[level]
}
