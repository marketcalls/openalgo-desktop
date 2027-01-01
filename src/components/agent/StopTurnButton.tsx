import { Square } from 'lucide-react'
import { Button } from '@/components/ui/button'

/** Stop, which ends the turn on the server. */
export function StopTurnButton({ onStop }: { onStop: () => void }) {
  return (
    <Button
      type="button"
      size="icon-sm"
      variant="outline"
      onClick={onStop}
      aria-label="Stop the running turn"
      title="Stop"
      data-testid="stop-turn"
    >
      <Square className="h-3.5 w-3.5 fill-current" aria-hidden />
    </Button>
  )
}
