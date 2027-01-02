import type { AnyBot } from '@/api/agent'
import { BotAvatar } from '@/components/agent/BotAvatar'
import { SetupCard } from '@/components/agent/SetupCard'

interface EmptyThreadProps {
  look: AnyBot
  started: boolean
  /** What a new bot's first chat offers; null for every other chat. */
  setup: {
    describing: boolean
    disabled: boolean
    onPick: (job: string) => void
    onOther: () => void
  } | null
}

/** What stands where the messages go while there are none. */
export function EmptyThread({ look, started, setup }: EmptyThreadProps) {
  if (setup) {
    return (
      <div className="flex min-h-full flex-col items-center justify-center gap-3 px-6 py-4 text-center">
        <BotAvatar color={look.color} faceColor={look.face_color} shape={look.shape} size={64} />
        {setup.describing ? (
          <p className="max-w-sm text-sm leading-relaxed text-text-2">
            Describe the job below, and {look.name} sets itself up for it.
          </p>
        ) : (
          <SetupCard
            botName={look.name}
            disabled={setup.disabled}
            onPick={setup.onPick}
            onOther={setup.onOther}
          />
        )}
      </div>
    )
  }
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 px-6 text-center">
      <BotAvatar color={look.color} faceColor={look.face_color} shape={look.shape} size={64} />
      {!started ? (
        <>
          <p className="text-sm font-semibold text-foreground">Ask {look.name}</p>
          <p className="max-w-sm text-sm leading-relaxed text-text-2">
            It reads your account, quotes and charts through the same services the rest of OpenAlgo
            uses, and answers from what they return.
          </p>
        </>
      ) : (
        /* A conversation is open and holds nothing. Saying so matters:
           the welcome copy above is what an operator sees with nothing
           selected at all, so reusing it here reads as a thread that
           failed to load rather than one that is genuinely empty. A row
           gets into this state when a run was interrupted before its
           first message was stored. */
        <>
          <p className="text-sm font-semibold text-foreground">This conversation is empty</p>
          <p className="max-w-sm text-sm leading-relaxed text-text-2">
            Nothing was stored against it, which happens when a run was interrupted before it
            answered. Ask something below to carry on in this thread.
          </p>
        </>
      )}
    </div>
  )
}
