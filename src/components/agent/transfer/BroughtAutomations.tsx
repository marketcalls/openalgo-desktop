/**
 * The automations and price watches a bot of a file brings, each named with
 * what it asks for, when it runs and the page it looks at. They come in
 * switched off, and this is where the trader reads them first.
 */

import type { TransferBotReview } from '@/api/agentTransfer'
import { chartWords } from '@/lib/agent/automationCode'
import { istTime } from '@/lib/agent/istTime'
import { WholeCode } from '../WholeCode'

export function BroughtAutomations({ bot }: { bot: TransferBotReview }) {
  const { automations, price_watches: watches } = bot
  if (automations.length === 0 && watches.length === 0) return null
  return (
    <section aria-label={`What ${bot.name} would do by itself`} className="space-y-2 text-xs">
      <p className="text-muted-foreground">
        Comes in switched off, and stays off until you turn it on. None of it may offer you orders.
      </p>
      <ul className="space-y-2">
        {automations.map((automation) => (
          <li
            key={`${automation.name} ${automation.when} ${automation.task}`}
            className="space-y-1 rounded-md bg-muted/60 px-2 py-1.5"
          >
            <p>
              <span className="font-medium">{automation.name}</span>: {automation.when}
            </p>
            <p className="whitespace-pre-wrap break-words">{automation.task}</p>
            {automation.page ? (
              <p className="break-all">
                Asks the bot only when this page changed: {automation.page}
              </p>
            ) : null}
            {automation.code !== null && automation.chart !== null ? (
              <>
                <p>
                  {automation.kind === 'check'
                    ? 'Asks the bot only when its code raises an alert'
                    : 'Runs its code, with no AI'}
                  , on {chartWords(automation.chart)}.
                </p>
                <WholeCode code={automation.code} what="code" />
              </>
            ) : null}
            {automation.kind === 'code' ? null : (
              <p className="text-muted-foreground">
                Up to {automation.ai_runs_per_day} AI runs a day
                {automation.web_search ? ', may search the web' : ''}
              </p>
            )}
            {automation.notes.map((note) => (
              <p key={note} className="text-muted-foreground">
                {note}
              </p>
            ))}
          </li>
        ))}
        {watches.map((watch) => (
          <li
            key={`${watch.symbol} ${watch.exchange} ${watch.when}`}
            className="space-y-1 rounded-md bg-muted/60 px-2 py-1.5"
          >
            <p>
              <span className="font-medium">Price watch</span>: {watch.symbol} ({watch.exchange}){' '}
              {watch.when}, until {istTime(watch.expires_at)}
            </p>
            <p className="whitespace-pre-wrap break-words">It then tells the bot: {watch.note}</p>
          </li>
        ))}
      </ul>
      {automations.some((automation) => automation.web_search) ? (
        <p className="text-muted-foreground">
          The web searches of an automation use only words you typed yourself. Write its task again
          in your own words before you count on them.
        </p>
      ) : null}
    </section>
  )
}
