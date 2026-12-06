import { KeyRound } from 'lucide-react'
import { Link } from 'react-router'
import { Button } from '@/components/ui/button'

/**
 * Desktop departure from the web's Connected devices page. On the web the
 * trader opens the approval page from the link the device shows, typed into
 * a browser's address bar. The desktop window has no address bar, so the
 * page offers the way in: the approval page (`/device`) asks for the code
 * the device shows when it is opened without one.
 */
export function ApproveWithCode() {
  return (
    <Button asChild variant="outline" size="sm" className="w-fit">
      <Link to="/device">
        <KeyRound className="h-4 w-4 mr-2" aria-hidden="true" />
        Approve a sign-in with a code
      </Link>
    </Button>
  )
}
