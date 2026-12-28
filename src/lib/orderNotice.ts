import { toast } from 'sonner'

/** What the server says about an order: the payload of `order_notification`. */
export interface OrderNotice {
  symbol?: string
  status?: string
  message?: string
  /** A later notice with the same id takes the place of the earlier one. */
  id?: string
  /** Shown until the trader closes it, whichever alerts they have switched off. */
  stays?: boolean
}

export type NoticeType = 'success' | 'error' | 'warning' | 'info'

export function noticeType(status: string | undefined): NoticeType {
  const said = String(status ?? '').toLowerCase()
  if (said.includes('success')) return 'success'
  if (said.includes('error') || said.includes('reject')) return 'error'
  if (said.includes('pending') || said.includes('warning')) return 'warning'
  return 'info'
}

/** Shows a notice that stays, in place of the one before it with the same id. */
export function showUntilClosed(id: string, type: NoticeType, message: string) {
  toast[type](message, { id, duration: Number.POSITIVE_INFINITY, closeButton: true })
}
