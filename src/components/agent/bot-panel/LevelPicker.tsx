import { Check } from 'lucide-react'
import { useId } from 'react'
import type { CommandSettings, CommandSettingsChange } from '@/api/agentCommands'
import { cn } from '@/lib/utils'
import { ROW, SectionLabel } from './rows'

interface LevelPickerProps {
  settings: CommandSettings
  title: string
  note: string
  disabled: boolean
  onPick: (change: CommandSettingsChange) => void
}

/** The approval levels, each with what it lets the bot do without asking. */
export function LevelPicker({ settings, title, note, disabled, onPick }: LevelPickerProps) {
  const id = useId()
  return (
    <section>
      <SectionLabel>
        <span id={id}>{title}</span>
      </SectionLabel>
      <p className="mx-1 mb-2 text-[13px] leading-[1.45] text-muted-foreground">{note}</p>
      <div
        role="radiogroup"
        aria-labelledby={id}
        className="divide-y divide-foreground/[0.05] overflow-hidden rounded-xl bg-card ring-1 ring-inset ring-foreground/[0.06]"
      >
        {settings.levels.map((choice) => {
          const picked = choice.level === settings.approval_level
          return (
            <label
              key={choice.level}
              className={cn(
                ROW,
                'cursor-pointer items-start hover:bg-foreground/[0.03] has-[:disabled]:cursor-default has-[:disabled]:opacity-60 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-ring'
              )}
            >
              <input
                type="radio"
                name={`${id}-level`}
                value={choice.level}
                checked={picked}
                disabled={disabled}
                aria-labelledby={`${id}-${choice.level}`}
                aria-describedby={`${id}-${choice.level}-hint`}
                onChange={() => onPick({ level: choice.level })}
                className="sr-only"
              />
              <span className="mt-0.5 flex size-4 shrink-0 items-center justify-center text-foreground">
                {picked ? <Check size={15} aria-hidden /> : null}
              </span>
              <span className="min-w-0 flex-1">
                <span id={`${id}-${choice.level}`} className="block text-[14px] font-medium">
                  {choice.label}
                </span>
                <span
                  id={`${id}-${choice.level}-hint`}
                  className={cn(
                    'mt-px block text-[13px] leading-[1.35]',
                    choice.level === 'full'
                      ? 'text-amber-800 dark:text-amber-200'
                      : 'text-muted-foreground'
                  )}
                >
                  {choice.approval_hint}
                </span>
              </span>
            </label>
          )
        })}
      </div>
    </section>
  )
}
