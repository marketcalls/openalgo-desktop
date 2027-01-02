// Desktop-only: one part of a new bot's proposal, whole, and as fields.

import type { ProposedAutomation, SetupPart, SetupValue } from '@/api/agentSetup'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { PART_LABELS, TEXT_LIMITS } from '@/lib/agent/setupProposal'

/** What each tool is for, by its key. */
export type ToolNames = ReadonlyMap<string, string>

const WHOLE = 'text-sm leading-relaxed whitespace-pre-wrap text-foreground wrap-anywhere'

function ToolList({ title, keys, names }: { title: string; keys: string[]; names: ToolNames }) {
  if (keys.length === 0) return null
  return (
    <div className="space-y-1">
      <p className="text-xs text-text-2">{title}</p>
      <ul className="list-disc space-y-0.5 pl-5 text-sm text-foreground">
        {keys.map((key) => (
          <li key={key}>{names.get(key) ?? key}</li>
        ))}
      </ul>
    </div>
  )
}

interface PartTextProps {
  value: SetupValue
  /** The tools the bot had when it proposed this. */
  has: string[]
  names: ToolNames
}

/** A part as it would be saved: every word of it, as plain text. */
export function PartText({ value, has, names }: PartTextProps) {
  if (typeof value === 'string') return <p className={WHOLE}>{value}</p>
  if (Array.isArray(value)) {
    return (
      <div className="space-y-2">
        {value.length === 0 ? <p className={WHOLE}>No tools at all</p> : null}
        <ToolList title="Keeps" keys={value} names={names} />
        <ToolList
          title="Goes without"
          keys={has.filter((key) => !value.includes(key))}
          names={names}
        />
      </div>
    )
  }
  return (
    <div className="space-y-1">
      <p className="text-sm font-medium text-foreground wrap-anywhere">{value.name}</p>
      <p className={WHOLE}>{value.task}</p>
      <p className="text-xs leading-relaxed text-text-2 wrap-anywhere">
        {value.when}. {value.web_search ? 'It may search the web.' : 'It does not search the web.'}{' '}
        It is offered no orders.
      </p>
    </div>
  )
}

interface PartFieldsProps extends PartTextProps {
  part: SetupPart
  onChange: (value: SetupValue) => void
}

/** A part as the trader changes it before they save it. */
export function PartFields({ part, value, has, names, onChange }: PartFieldsProps) {
  const label = PART_LABELS[part]
  if (Array.isArray(value)) {
    return (
      <fieldset className="space-y-1.5">
        <legend className="sr-only">{label}</legend>
        {has.map((key) => (
          <label key={key} className="flex cursor-pointer items-start gap-2 text-sm">
            <Checkbox
              className="mt-0.5"
              checked={value.includes(key)}
              onCheckedChange={(checked) =>
                onChange(
                  has.filter((one) => (one === key ? checked === true : value.includes(one)))
                )
              }
            />
            <span>{names.get(key) ?? key}</span>
          </label>
        ))}
      </fieldset>
    )
  }
  if (typeof value !== 'string') return <AutomationFields value={value} onChange={onChange} />
  if (part === 'name') {
    return (
      <Input
        aria-label={label}
        value={value}
        maxLength={TEXT_LIMITS.name}
        onChange={(event) => onChange(event.target.value)}
      />
    )
  }
  const long = part === 'instructions'
  return (
    <Textarea
      aria-label={label}
      value={value}
      maxLength={long ? TEXT_LIMITS.instructions : TEXT_LIMITS.description}
      rows={long ? 8 : 2}
      onChange={(event) => onChange(event.target.value)}
      className="resize-y text-sm leading-relaxed"
    />
  )
}

function AutomationFields({
  value,
  onChange,
}: {
  value: ProposedAutomation
  onChange: (value: ProposedAutomation) => void
}) {
  return (
    <div className="space-y-2">
      <Input
        aria-label="Automation name"
        value={value.name}
        maxLength={TEXT_LIMITS.name}
        onChange={(event) => onChange({ ...value, name: event.target.value })}
      />
      <Textarea
        aria-label="What to do each run"
        value={value.task}
        maxLength={TEXT_LIMITS.task}
        rows={4}
        onChange={(event) => onChange({ ...value, task: event.target.value })}
        className="resize-y text-sm leading-relaxed"
      />
      <label className="block space-y-1">
        <span className="text-xs text-text-2">When it runs, such as: every weekday at 15:20</span>
        <Input
          value={value.when}
          maxLength={TEXT_LIMITS.when}
          onChange={(event) => onChange({ ...value, when: event.target.value })}
        />
      </label>
    </div>
  )
}
