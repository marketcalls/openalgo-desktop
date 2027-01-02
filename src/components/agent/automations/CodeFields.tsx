// Desktop: the code of an automation, in OpenScript, and the chart it runs on.
// The web asks for Python here.

import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Textarea } from '@/components/ui/textarea'
import {
  CODE_CHARS,
  MAX_TIME_LIMIT,
  MIN_TIME_LIMIT,
  SCRIPT_INTERVALS,
  TIME_LIMIT,
} from '@/lib/agent/automationCode'
import type { AutomationDraft } from '@/lib/agent/automationDraft'
import { EXCHANGES } from '@/lib/flow/constants'
import { Field } from './parts'

const SYMBOL_CHARS = 64
const PLACEHOLDER = `version 1

mean = sma(close, 20)

study("Above its 20 bar average", overlay = true)

plot(mean, "SMA 20")

if crossUp(close, mean)
    alert("Closed above its 20 bar average", id = "above")`

const CHECK_HINT =
  'OpenScript, run over the last 1,000 closed bars. An alert() on a new bar wakes the bot with what it says; without one the bot is not asked.'
const CODE_HINT =
  'OpenScript, run over the last 1,000 closed bars. Each alert() on a new bar is sent to you with the last values it plots. A script without any alert() sends its values for every new bar.'

type SetDraft = <K extends keyof AutomationDraft>(key: K, value: AutomationDraft[K]) => void

function Choice({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: string
  options: readonly string[]
  onChange: (value: string) => void
}) {
  return (
    <Field label={label}>
      {(id) => (
        <Select value={value} onValueChange={onChange}>
          <SelectTrigger id={id}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {options.map((option) => (
              <SelectItem key={option} value={option}>
                {option}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </Field>
  )
}

/** The script, its chart and how long a run of it may take. */
export function CodeFields({ draft, set }: { draft: AutomationDraft; set: SetDraft }) {
  return (
    <>
      <Field label="Code" hint={draft.runKind === 'check' ? CHECK_HINT : CODE_HINT}>
        {(id) => (
          <Textarea
            id={id}
            value={draft.code}
            rows={12}
            maxLength={CODE_CHARS}
            required
            spellCheck={false}
            placeholder={PLACEHOLDER}
            className="font-mono text-xs leading-relaxed"
            onChange={(event) => set('code', event.target.value)}
          />
        )}
      </Field>
      <div className="grid gap-4 sm:grid-cols-3">
        <Field label="Symbol">
          {(id) => (
            <Input
              id={id}
              value={draft.chartSymbol}
              maxLength={SYMBOL_CHARS}
              required
              placeholder="NIFTY"
              onChange={(event) => set('chartSymbol', event.target.value.toUpperCase())}
            />
          )}
        </Field>
        <Choice
          label="Exchange"
          value={draft.chartExchange}
          options={EXCHANGES.map(({ value }) => value)}
          onChange={(value) => set('chartExchange', value)}
        />
        <Choice
          label="Bars"
          value={draft.chartInterval}
          options={SCRIPT_INTERVALS}
          onChange={(value) => set('chartInterval', value)}
        />
      </div>
      <Field
        label="Time limit, in seconds"
        hint={`A run is stopped after this long. ${MIN_TIME_LIMIT} to ${MAX_TIME_LIMIT}.`}
      >
        {(id) => (
          <Input
            id={id}
            type="number"
            inputMode="numeric"
            min={MIN_TIME_LIMIT}
            max={MAX_TIME_LIMIT}
            value={draft.timeLimit > 0 ? draft.timeLimit : ''}
            placeholder={String(TIME_LIMIT)}
            className="w-32"
            onChange={(event) => set('timeLimit', Number(event.target.value) || 0)}
          />
        )}
      </Field>
    </>
  )
}
