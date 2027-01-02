import { type LucideIcon, Radar, Sparkles } from 'lucide-react'
import { useId } from 'react'
import { Input } from '@/components/ui/input'
import { type AutomationDraft, RUN_KINDS, type RunKind } from '@/lib/agent/automationDraft'
import { cn } from '@/lib/utils'
import { Field } from './parts'

const URL_CHARS = 2000
const KIND_ICON: Record<RunKind, LucideIcon> = { ai: Sparkles, check: Radar }
type SetDraft = <K extends keyof AutomationDraft>(key: K, value: AutomationDraft[K]) => void

/** AI, or Check then AI: one bordered row each. */
export function KindChoice({
  value,
  onChange,
}: {
  value: RunKind
  onChange: (kind: RunKind) => void
}) {
  const id = useId()
  return (
    <div className="space-y-2">
      <p id={id} className="text-sm font-medium">
        What runs
      </p>
      <div role="radiogroup" aria-labelledby={id} className="space-y-2">
        {RUN_KINDS.map(({ kind, label, hint }) => {
          const Icon = KIND_ICON[kind]
          const chosen = value === kind
          return (
            <label
              key={kind}
              className={cn(
                'flex cursor-pointer items-start gap-3 rounded-md border border-line px-3.5 py-3 transition-colors has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-ring motion-reduce:transition-none',
                chosen ? 'border-brand bg-brand-soft' : 'hover:bg-raised'
              )}
            >
              <input
                type="radio"
                name={`${id}-kind`}
                value={kind}
                checked={chosen}
                aria-labelledby={`${id}-${kind}`}
                aria-describedby={`${id}-${kind}-hint`}
                onChange={() => onChange(kind)}
                className="sr-only"
              />
              <Icon aria-hidden className="mt-0.5 size-4 shrink-0" />
              <span className="min-w-0">
                <span id={`${id}-${kind}`} className="block text-sm font-medium">
                  {label}
                </span>
                <span id={`${id}-${kind}-hint`} className="block text-xs text-muted-foreground">
                  {hint}
                </span>
              </span>
            </label>
          )
        })}
      </div>
    </div>
  )
}

/** The page a check reads before the bot wakes. */
export function CheckFields({ draft, set }: { draft: AutomationDraft; set: SetDraft }) {
  return (
    <section aria-label="The check" className="space-y-4">
      <Field
        label="Page to watch"
        hint="It reads the page's words each run and wakes the bot only when they change, with what changed. The first read is kept quietly. Public pages only. Each read is one of today's web calls, with your Exa, Firecrawl or TinyFish key, or from this computer when there is none."
      >
        {(id) => (
          <Input
            id={id}
            type="url"
            value={draft.url}
            maxLength={URL_CHARS}
            required
            placeholder="https://www.nseindia.com/companies-listing/corporate-filings-announcements"
            onChange={(event) => set('url', event.target.value)}
          />
        )}
      </Field>
    </section>
  )
}
