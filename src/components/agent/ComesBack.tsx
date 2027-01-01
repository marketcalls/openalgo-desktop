import { CheckBacks } from '@/components/agent/CheckBacks'
import { Watches } from '@/components/agent/Watches'
import { useCheckBacks } from '@/lib/agent/checkBacks'
import { useReportChannels } from '@/lib/agent/routines'
import { useWatches } from '@/lib/agent/watches'

/** What brings the bot back to a chat by itself: a time it set, and a price or an order it watches. */
export function ComesBack({
  conversationId,
  botName,
}: {
  conversationId: number | null
  botName: string
}) {
  const checkBacks = useCheckBacks(conversationId)
  const watches = useWatches(conversationId)
  const { channels } = useReportChannels()
  return (
    <>
      <CheckBacks
        items={checkBacks.items}
        error={checkBacks.error}
        botName={botName}
        onCancel={checkBacks.cancel}
        channels={channels}
        onSendTo={checkBacks.sendTo}
      />
      <Watches
        items={watches.items}
        error={watches.error}
        botName={botName}
        onCancel={watches.cancel}
        channels={channels}
        onSendTo={watches.sendTo}
      />
    </>
  )
}
