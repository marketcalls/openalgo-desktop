/**
 * Desktop: handing the composer a file, from anywhere in the chat.
 *
 * A connector's view may write a message (`ui/message`). The web sends it as a
 * turn of the trader's. Here it is never theirs: it goes to the message box as
 * a file, which the trader sees, may take off and sends with words of their
 * own, and OpenAlgo reads only those words as what the trader said. Like
 * `prefillComposer`, this sends nothing.
 */

type Target = (file: File) => void

const targets = new Set<Target>()

/** Registers a mounted composer; returns how to take it back. */
export function subscribeComposerFiles(target: Target): () => void {
  targets.add(target)
  return () => {
    targets.delete(target)
  }
}

/** Attaches `file` to the message being written. False where there is no composer. */
export function attachToComposer(file: File): boolean {
  const target = [...targets].pop()
  target?.(file)
  return target !== undefined
}
