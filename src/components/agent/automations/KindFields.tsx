import { FileCode, type LucideIcon, Radar, Sparkles } from 'lucide-react'
import { useId } from 'react'
import { Input } from '@/components/ui/input'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  type AutomationDraft,
  type CheckType,
  RUN_KINDS,
  type RunKind,
} from '@/lib/agent/automationDraft'
import { cn } from '@/lib/utils'
import { CodeFields } from './CodeFields'
import { Field } from './parts'

const URL_CHARS = 2000
const KIND_ICON: Record<RunKind, LucideIcon> = { code: FileCode, ai: Sparkles, check: Radar }
const CHECK_TYPES: { type: CheckType; label: string }[] = [
  { type: 'url', label: 'Watch a page' },
  { type: 'code', label: 'Run code' },
]
type SetDraft = <K extends keyof AutomationDraft>(key: K, value: AutomationDraft[K]) => void

/** Code, AI, or Check then AI: one bordered row each. */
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

/** What a check looks at before the bot wakes: a page, or its own code. */
export function CheckFields({
  draft,
  set,
  fixed,
}: {
  draft: AutomationDraft
  set: SetDraft
  /** A stored check keeps its type; its address or its code can change. */
  fixed: boolean
}) {
  return (
    <section aria-label="The check" className="space-y-4">
      {fixed ? null : (
        <div className="space-y-2">
          <p className="text-sm font-medium">The check</p>
          <Tabs
            value={draft.checkType}
            onValueChange={(value) => {
              const chosen = CHECK_TYPES.find(({ type }) => type === value)
              if (chosen) set('checkType', chosen.type)
            }}
          >
            <TabsList aria-label="The check" className="w-full">
              {CHECK_TYPES.map(({ type, label }) => (
                // The fields below are no panel of these tabs, so none is named.
                <TabsTrigger key={type} value={type} aria-controls={undefined}>
                  {label}
                </TabsTrigger>
              ))}
            </TabsList>
          </Tabs>
        </div>
      )}
      {draft.checkType === 'code' ? (
        <CodeFields draft={draft} set={set} />
      ) : (
        <PageField draft={draft} set={set} />
      )}
    </section>
  )
}

function PageField({ draft, set }: { draft: AutomationDraft; set: SetDraft }) {
  return (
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
  )
}
