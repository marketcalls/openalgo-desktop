import { X } from 'lucide-react'

/** Over the message box after Something else: the next message is the bot's job. */
export function SetupJobNote({ botName, onBack }: { botName: string; onBack: () => void }) {
  return (
    <div className="flex w-fit items-center gap-2 self-start rounded-full bg-raised px-3 py-1 text-xs text-text-2">
      <span>Your next message is the job {botName} sets itself up for</span>
      <button
        type="button"
        onClick={onBack}
        aria-label="Back to the starting points"
        className="rounded-full p-0.5 hover:bg-pressed hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring pointer-coarse:p-2"
      >
        <X className="h-3.5 w-3.5" aria-hidden />
      </button>
    </div>
  )
}
