import * as SwitchPrimitives from '@radix-ui/react-switch'
import * as React from 'react'

import { cn } from '@/lib/utils'

/**
 * Desktop: on a phone an unseen ::after gives the 28 by 16 track a 44 by 44
 * touch area. It is measured from inside the 1px border, hence 9 and 15.
 */
const TOUCH_AREA =
  'relative max-md:after:absolute max-md:after:-inset-x-[9px] max-md:after:-inset-y-[15px]'

const Switch = React.forwardRef<
  React.ElementRef<typeof SwitchPrimitives.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitives.Root>
>(({ className, ...props }, ref) => (
  <SwitchPrimitives.Root
    className={cn(
      'peer inline-flex h-4 w-7 shrink-0 cursor-pointer items-center rounded-full border p-px transition-colors outline-none focus-visible:outline-solid focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-brand data-[state=checked]:bg-brand data-[state=unchecked]:border-edge data-[state=unchecked]:bg-raised',
      TOUCH_AREA,
      className
    )}
    {...props}
    ref={ref}
  >
    <SwitchPrimitives.Thumb
      className={cn(
        // The 28 track less its 1px edge and 1px padding each side leaves 12 of travel.
        'pointer-events-none block size-3 rounded-full ring-0 transition-transform data-[state=checked]:translate-x-3 data-[state=checked]:bg-on-brand data-[state=unchecked]:translate-x-0 data-[state=unchecked]:bg-text-3'
      )}
    />
  </SwitchPrimitives.Root>
))
Switch.displayName = SwitchPrimitives.Root.displayName

export { Switch }
