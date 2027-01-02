import { useCallback, useState } from 'react'
import type { AnyBot } from '@/api/agent'
import { prefillComposer } from './composer'
import { offersSetup } from './setup'

export interface BotSetup {
  /** The chat is new and its bot can set itself up in it. */
  offered: boolean
  /** The next message is the job, after Something else on the card. */
  describing: boolean
  describe: () => void
  endDescribing: () => void
}

/** Where a new chat stands with its bot's setup card. */
export function useBotSetup(bot: AnyBot | null, newChat: boolean): BotSetup {
  const botId = bot?.id ?? null
  const [describingFor, setDescribingFor] = useState<number | null>(null)
  const offered = newChat && offersSetup(bot)
  const describe = useCallback(() => {
    setDescribingFor(botId)
    prefillComposer('')
  }, [botId])
  const endDescribing = useCallback(() => setDescribingFor(null), [])
  return { offered, describing: offered && describingFor === botId, describe, endDescribing }
}
