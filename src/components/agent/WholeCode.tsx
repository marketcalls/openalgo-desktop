// Desktop: a script as the trader reads it before it may run. All of it is on the
// page: nothing is folded away, long lines go on below their number instead of out
// of sight to the right, and what could still be overlooked is said above it.

import { codeLines, easyToMiss } from '@/lib/agent/automationCode'

export function WholeCode({ code, what }: { code: string; what: string }) {
  const lines = codeLines(code)
  const title = `The whole ${what}, ${lines.length} ${lines.length === 1 ? 'line' : 'lines'}`
  return (
    <section aria-label={title} className="mt-2">
      <p className="text-[11px] text-muted-foreground">{title}:</p>
      {easyToMiss(lines).map((said) => (
        <p key={said} className="mt-1 text-xs font-medium text-foreground">
          {said}
        </p>
      ))}
      <ol className="mt-1 rounded-md border bg-muted p-2 font-mono text-[11px] leading-relaxed">
        {lines.map(({ number, text }) => (
          <li key={number} className="grid grid-cols-[4ch_minmax(0,1fr)] gap-x-2">
            <span aria-hidden className="text-right text-muted-foreground select-none">
              {number}
            </span>
            <code className="min-h-[1lh] whitespace-break-spaces wrap-anywhere">{text}</code>
          </li>
        ))}
      </ol>
    </section>
  )
}
