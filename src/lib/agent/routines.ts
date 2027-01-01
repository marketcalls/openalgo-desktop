import { useQuery } from '@tanstack/react-query'
import {
  agentErrorMessage,
  agentQueryKeys,
  listReportChannels,
  type ReportChannel,
} from '@/api/agent'

const NO_CHANNELS: ReportChannel[] = []

export interface ReportChannelsResult {
  /** The channels set up now; empty until they are read. */
  channels: ReportChannel[]
  loading: boolean
  /** Why they could not be read; null when they were. */
  error: string | null
  retry: () => void
}

/** The channels set up now, which a routine's "Also send to" may choose. */
export function useReportChannels(): ReportChannelsResult {
  const channels = useQuery({
    queryKey: agentQueryKeys.reportChannels(),
    queryFn: listReportChannels,
  })
  return {
    channels: channels.data ?? NO_CHANNELS,
    loading: channels.isPending,
    error: channels.isError
      ? agentErrorMessage(channels.error, 'Could not read which alert channels are set up')
      : null,
    retry: () => void channels.refetch(),
  }
}
