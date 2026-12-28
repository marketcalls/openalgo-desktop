import { AccountControls } from '@/components/layout/AccountControls'
import { RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'
import { useGuardedNavigate } from './FlowLeaveGuard'

/**
 * Desktop departure from the web's Flow editor header (lead follow-up
 * 2026-10-30). The web's `EditorAccount` draws its own copy of the account
 * controls: its mode switch shows no toast and no sandbox warning, and its
 * profile menu lacks the desktop's Check for Updates. Here the editor shows the
 * app's own AccountControls in the toolbar size, which draws the same plate,
 * buttons and avatar, inside the web's cluster: the rule before it from 1280,
 * and 36 targets on a tablet. The profile menu goes through the editor's
 * guarded navigate so unsaved changes are asked about first.
 */
export function FlowEditorAccountControls({ className }: { className?: string }) {
  const navigate = useGuardedNavigate()
  return (
    <div className={cn('flex shrink-0 items-center gap-1 md:max-xl:[&_button]:size-9', className)}>
      <span aria-hidden="true" className={cn('mr-1 hidden h-5 border-l xl:block', RULE_LINE)} />
      <AccountControls variant="toolbar" menu="pages" onNavigate={(href) => navigate(href)} />
    </div>
  )
}
