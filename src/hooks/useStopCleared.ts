/**
 * Desktop: calls `onCleared` when OpenAlgo has removed a stop because its
 * position is flat. The books are read again then: the read after the exit
 * order can come before the broker shows the exit, and the closed position
 * would stay on the page with its Close button.
 */
import { useEffect } from 'react'
import { useSocketContext } from '@/components/socket/SocketProvider'

export function useStopCleared(onCleared: () => void): void {
  const { socket } = useSocketContext()
  useEffect(() => {
    if (!socket) return
    const onUpdate = (update?: { cleared?: boolean }) => {
      if (update?.cleared) onCleared()
    }
    socket.on('scalping_sl_update', onUpdate)
    return () => {
      socket.off('scalping_sl_update', onUpdate)
    }
  }, [socket, onCleared])
}
