import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ReactQueryDevtools } from '@tanstack/react-query-devtools'
import type { ReactNode } from 'react'
import { Toaster } from '@/components/ui/sonner'
import { MarketDataProvider } from '@/contexts/MarketDataContext'
import { useAlertStore } from '@/stores/alertStore'

// Desktop: the server is this computer, so nothing waits for the internet.
// By default the library holds every read and every button back while the
// browser says it is offline, and sends what was pressed once it is online
// again: a Live run started by itself long after the trader pressed Start, and
// Stop or the kill switch did not reach OpenAlgo until then.
const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 1000 * 60, // 1 minute
      refetchOnWindowFocus: true,
      retry: 1,
      networkMode: 'always',
      // Off by default with `always`; what the broker has to say is new then.
      refetchOnReconnect: true,
    },
    mutations: { networkMode: 'always' },
  },
})

interface ProvidersProps {
  children: ReactNode
}

export function Providers({ children }: ProvidersProps) {
  const { position, maxVisibleToasts, duration } = useAlertStore()

  return (
    <QueryClientProvider client={queryClient}>
      <MarketDataProvider>{children}</MarketDataProvider>
      <Toaster
        position={position}
        richColors
        visibleToasts={maxVisibleToasts}
        duration={duration}
        closeButton
      />
      <ReactQueryDevtools initialIsOpen={false} />
    </QueryClientProvider>
  )
}
